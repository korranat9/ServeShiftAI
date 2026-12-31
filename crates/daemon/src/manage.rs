use crate::api::Problem;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use registry::accounts::{Accounts, Identity};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Clone)]
pub struct StreamAccess(Accounts, Option<[u8; 32]>);
impl StreamAccess {
    pub async fn reserve(&self, who: &Identity) -> Result<(), Problem> {
        if who.uid.is_empty() {
            return Ok(());
        }
        let db = self.0.clone();
        let uid = who.uid.clone();
        match tokio::task::spawn_blocking(move || db.reserve_request(&uid)).await {
            Ok(Ok(None)) => Ok(()),
            Ok(Ok(Some(reason))) => Err(Problem(StatusCode::TOO_MANY_REQUESTS, reason)),
            _ => Err(Problem(StatusCode::SERVICE_UNAVAILABLE, "policy_storage")),
        }
    }
    pub async fn record(&self, who: &Identity, service: &str) {
        if who.uid.is_empty() {
            return;
        }
        let db = self.0.clone();
        let uid = who.uid.clone();
        let service = service.to_owned();
        if !matches!(
            tokio::task::spawn_blocking(move || db.record_admission(&uid, &service)).await,
            Ok(Ok(()))
        ) {
            eprintln!("Could not record service usage");
        }
    }

    pub async fn valid(&self, uid: &str, service: &str) -> bool {
        let Some(key) = self.1 else {
            return uid.is_empty();
        };
        let accounts = self.0.clone();
        matches!(tokio::task::spawn_blocking(move||accounts.lookup(&key)).await,
   Ok(Ok(Some(user))) if matches!(user.scope.as_str(),"api"|"session") && user.role!="viewer" && user.uid==uid && user.allows(service))
    }
}
#[derive(Clone)]
pub struct Auth(pub Accounts, pub Option<String>, pub bool);
pub async fn authenticate(
    State(Auth(accounts, expected, console)): State<Auth>,
    mut req: Request,
    next: Next,
) -> Response {
    let authorization = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    // The console explicitly opts into inference. Ordinary API clients still need API keys.
    let preview = !console && authorization.starts_with("Session ");
    let token = authorization
        .strip_prefix(if preview { "Session " } else { "Bearer " })
        .unwrap_or("");
    let deny = || Problem(StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    let digest = Sha256::digest(token.as_bytes());
    let who = if !preview
        && expected.is_some_and(|t| bool::from(t.as_bytes().ct_eq(token.as_bytes())))
    {
        Identity {
            name: String::new(),
            uid: String::new(),
            role: "owner".into(),
            scope: "legacy".into(),
            services: None,
        }
    } else {
        if !token.starts_with("ssa_") {
            return deny();
        }
        let lookup = accounts.clone();
        let Ok(Ok(Some(who))) = tokio::task::spawn_blocking(move || lookup.lookup(&digest)).await
        else {
            return deny();
        };
        if (preview && who.scope != "session")
            || (!preview && console == (who.scope == "api"))
            || (!console && who.role == "viewer")
            || (who.scope == "console" && who.role == "client")
        {
            return deny();
        }
        who
    };
    let path = req.uri().path();
    if console {
        let allowed = match who.role.as_str() {
            "owner" => true,
            "admin" => !matches!(
                path,
                "/admin/accounts" | "/admin/limits" | "/admin/setup" | "/admin/setup/invite"
            ),
            _ if path == "/admin/me" => who.scope == "session",
            "operator" if req.method() == Method::POST => path.starts_with("/admin/services/"),
            "operator" | "client" | "viewer" => {
                req.method() == Method::GET
                    && (path == "/admin/status" || path.starts_with("/admin/services/"))
            }
            _ => false,
        };
        if !allowed {
            return Problem(StatusCode::FORBIDDEN, "forbidden").into_response();
        }
    }
    if let Some(s) = path
        .strip_prefix("/admin/services/")
        .or_else(|| path.strip_prefix("/services/"))
        .or_else(|| path.strip_prefix("/comfy/"))
        && !who.allows(s.split('/').next().unwrap_or(""))
    {
        return Problem(StatusCode::NOT_FOUND, "not_found").into_response();
    }
    if !console {
        req.extensions_mut().insert(StreamAccess(
            accounts,
            (!who.uid.is_empty()).then(|| digest.into()),
        ));
    }
    req.extensions_mut().insert(who);
    next.run(req).await
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    action: String,
    name: String,
    role: Option<String>,
    enabled: Option<bool>,
    scope: Option<String>,
    services: Option<Vec<String>>,
    password: Option<String>,
}
fn invalid() -> Problem {
    Problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_account_action")
}
async fn change(
    State(db): State<Accounts>,
    axum::Extension(who): axum::Extension<Identity>,
    Json(c): Json<Change>,
) -> Result<Json<Value>, Problem> {
    tokio::task::spawn_blocking(move || {
        if who.scope == "session" && c.name == who.name {
            return Err(invalid());
        }
        if c.action == "password" {
            crate::login::reset(&db, &c.name, c.password.as_deref().ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            return Ok(Json(json!({"ok":true})));
        }
        if c.action == "issue" {
            let id = Uuid::new_v4().simple().to_string();
            let secret = format!("ssa_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
            db.issue(
                &c.name,
                &id,
                c.scope.as_deref().ok_or_else(invalid)?,
                &Sha256::digest(secret.as_bytes()),
            )
            .map_err(|_| invalid())?;
            return Ok(Json(json!({"id":id,"secret":secret})));
        }
        if c.action == "update" && (c.role.is_none() || c.enabled.is_none()) {
            return Err(invalid());
        }
        db.change(
            &c.action,
            &c.name,
            c.role.as_deref().unwrap_or("client"),
            c.enabled.unwrap_or(true),
        )
        .map_err(|_| invalid())?;
        Ok(Json(json!({"ok":true})))
    })
    .await
    .map_err(|_| invalid())?
}
pub fn routes(accounts: Accounts) -> Router<crate::api::App> {
    Router::new()
        .route(
            "/admin/usage",
            get(|State(db): State<Accounts>| async move {
                tokio::task::spawn_blocking(move || db.usage())
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .map(Json)
                    .ok_or(Problem(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "usage_unavailable",
                    ))
            }),
        )
        .route(
            "/admin/grants",
            get(|State(db): State<Accounts>| async move {
                let data = db.list().map_err(|_| invalid())?;
                Ok::<_, Problem>(Json(json!({"users":data["users"]})))
            })
            .post(
                |State(db): State<Accounts>, Json(c): Json<Change>| async move {
                    if c.action != "limit" && c.action != "all" {
                        return Err(invalid());
                    }
                    db.policy(
                        &c.name,
                        if c.action == "all" {
                            None
                        } else {
                            Some(c.services.ok_or_else(invalid)?)
                        },
                    )
                    .map_err(|_| invalid())?;
                    Ok(Json(json!({"ok":true})))
                },
            ),
        )
        .route(
            "/admin/accounts",
            get(|State(db): State<Accounts>| async move {
                tokio::task::spawn_blocking(move || db.list())
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .map(Json)
                    .ok_or_else(invalid)
            })
            .post(change),
        )
        .with_state(accounts)
}
