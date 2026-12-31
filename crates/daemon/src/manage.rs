use crate::api::Problem;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use registry::accounts::Accounts;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Clone)]
pub struct Auth(pub Accounts, pub String, pub bool);
pub async fn authenticate(
    State(Auth(accounts, expected, console)): State<Auth>,
    mut req: Request,
    next: Next,
) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|x| x.to_str().ok())
        .and_then(|x| x.strip_prefix("Bearer "))
        .unwrap_or("");
    let deny = || Problem(StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    let role = if bool::from(expected.as_bytes().ct_eq(token.as_bytes())) {
        "owner".to_owned()
    } else {
        if !token.starts_with("ssa_") {
            return deny();
        }
        let digest = Sha256::digest(token.as_bytes());
        let Ok(Ok(Some((role, scope)))) =
            tokio::task::spawn_blocking(move || accounts.lookup(&digest)).await
        else {
            return deny();
        };
        if (console && (scope != "console" || role == "client"))
            || (!console && (scope != "api" || role == "viewer"))
        {
            return deny();
        }
        role
    };
    if console {
        let path = req.uri().path();
        let allowed = match role.as_str() {
            "owner" => true,
            "admin" => path != "/admin/accounts",
            "operator" if req.method() == Method::POST => path.starts_with("/admin/services/"),
            "operator" | "viewer" => {
                req.method() == Method::GET
                    && (path == "/admin/status" || path.starts_with("/admin/services/"))
            }
            _ => false,
        };
        if !allowed {
            return Problem(StatusCode::FORBIDDEN, "forbidden").into_response();
        }
        req.extensions_mut().insert(role);
    }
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
}
fn invalid() -> Problem {
    Problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_account_action")
}
async fn change(State(db): State<Accounts>, Json(c): Json<Change>) -> Result<Json<Value>, Problem> {
    tokio::task::spawn_blocking(move || {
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
