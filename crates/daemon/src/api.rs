use crate::manage::{Auth, authenticate};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use registry::{Catalog, workflows::Workflows};
use runtime::{Failure, Scheduler};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct App {
    pub progress: crate::comfy::Progress,
    pub jobs: registry::jobs::Jobs,
    pub workflows: Workflows,
    pub events: tokio::sync::broadcast::Sender<(String, Value)>,
    pub scheduler: Scheduler,
    pub client: reqwest::Client,
}

pub struct Problem(pub StatusCode, pub &'static str);
impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(json!({"error":{"message":self.1,"type":"gateway_error","code":self.1}})),
        )
            .into_response()
    }
}
impl From<Failure> for Problem {
    fn from(value: Failure) -> Self {
        use Failure::*;
        use StatusCode as C;
        match value {
            Unknown => Self(C::NOT_FOUND, "not_found"),
            Expired => Self(C::GATEWAY_TIMEOUT, "queue_timeout"),
            Full => Self(C::TOO_MANY_REQUESTS, "queue_full"),
            Startup => Self(C::SERVICE_UNAVAILABLE, "startup_failed"),
            Shutdown => Self(C::SERVICE_UNAVAILABLE, "shutting_down"),
            Conflict => Self(C::CONFLICT, "busy_or_stale"),
            Invalid => Self(C::UNPROCESSABLE_ENTITY, "invalid_configuration"),
            Storage => Self(C::INTERNAL_SERVER_ERROR, "storage_failure"),
        }
    }
}
async fn models(
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(a): State<App>,
) -> Json<Value> {
    let items: Vec<_> = a
        .scheduler
        .snapshot()
        .catalog
        .services
        .into_iter()
        .filter(|s| s.enabled && who.allows(&s.id))
        .flat_map(|s| s.aliases)
        .map(|id| json!({"object":"model","id":id,"created":0,"owned_by":"local"}))
        .collect();
    Json(json!({"object":"list","data":items}))
}
#[derive(serde::Serialize)]
struct AdminStatus {
    idle_commands_enabled: bool,
    role: String,
    username: String,
    session: bool,
    #[serde(flatten)]
    snapshot: runtime::Snapshot,
    workflow_names: std::collections::BTreeMap<String, String>,
}
async fn status(
    State(a): State<App>,
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
) -> Json<AdminStatus> {
    let mut snapshot = a.scheduler.snapshot();
    snapshot.catalog.services.retain(|s| who.allows(&s.id));
    snapshot.services.retain(|s| who.allows(&s.id));
    snapshot.queue.retain(|t| who.allows(&t.service));
    snapshot.profiles.retain(|id, _| who.allows(id));
    snapshot.command_ids.retain(|id| who.allows(id));
    let workflow_names = snapshot
        .catalog
        .services
        .iter()
        .filter(|s| s.protocol == registry::Protocol::Comfy)
        .filter_map(|s| {
            a.workflows
                .get(&s.id)
                .map(|wf| (s.id.clone(), wf.name.clone()))
        })
        .collect();
    Json(AdminStatus {
        idle_commands_enabled: who.role == "owner"
            && who.scope == "session"
            && a.scheduler.commands_enabled(),
        role: who.role,
        username: who.name,
        session: who.scope == "session",
        snapshot,
        workflow_names,
    })
}
async fn save(
    State(a): State<App>,
    body: Result<Json<Catalog>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, Problem> {
    let Json(c) = body.map_err(|_| Problem(StatusCode::BAD_REQUEST, "invalid_catalog"))?;
    Ok(Json(json!({"revision":a.scheduler.update(c)?})))
}
async fn control(
    State(a): State<App>,
    Path((id, action)): Path<(String, String)>,
) -> Result<StatusCode, Problem> {
    if action == "drain" {
        a.scheduler.drain(&id)?
    } else {
        a.scheduler.control(&id, &action)?
    }
    Ok(StatusCode::ACCEPTED)
}

pub fn routes(
    scheduler: Scheduler,
    client: reqwest::Client,
    (admin, user, accounts, port): (
        Option<String>,
        Option<String>,
        registry::accounts::Accounts,
        u16,
    ),
    jobs: registry::jobs::Jobs,
    workflows: Workflows,
    packages: Vec<crate::packages::Package>,
) -> Router {
    crate::operations::monitor(accounts.clone(), scheduler.clone());
    let login = crate::login::Login::new(accounts.clone(), port);
    let inference = Router::new()
        .merge(crate::comfy::routes())
        .route("/v1/models", get(models))
        .route("/openapi.json", get(crate::schema::published))
        .route(
            "/services/{id}/{*rest}",
            axum::routing::any(crate::custom::handle),
        )
        .route("/services/{id}/", axum::routing::any(crate::custom::handle))
        .route("/v1/chat/completions", post(crate::chat::handle))
        .route("/v1/responses", post(crate::chat::handle))
        .route("/v1/embeddings", post(crate::chat::handle))
        .route("/v1/audio/speech", post(crate::chat::handle))
        .route("/v1/detections", post(crate::chat::handle))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .route_layer(middleware::from_fn_with_state(
            Auth(accounts.clone(), user, false),
            authenticate,
        ));
    let control = Router::new()
        .route("/admin/status", get(status))
        .route(
            "/admin/idle-commands",
            get(commands)
                .put(write_command)
                .layer(DefaultBodyLimit::max(65536)),
        )
        .route("/admin/maintenance", post(crate::maintenance::handle))
        .route(
            "/admin/services/{id}/openapi.json",
            get(crate::schema::single),
        )
        .route("/admin/catalog", axum::routing::put(save))
        .route("/admin/services/{id}/probe", post(crate::custom::probe))
        .route("/admin/services/{id}/{action}", post(control))
        .route("/admin/openapi", post(crate::custom::preview))
        .merge(crate::manage::routes(accounts.clone()))
        .merge(crate::operations::routes(accounts.clone()))
        .merge(login.private())
        .merge(crate::packages::routes(packages, scheduler.clone()))
        .route_layer(middleware::from_fn_with_state(
            Auth(accounts, admin, true),
            authenticate,
        ));
    Router::new().merge(inference).merge(control).merge(login.public())
        .route("/health",get(||async{Json(json!({"ok":true}))}))
        .route("/",get(||async{Html(include_str!("../../../web/index.html"))}))
        .route("/maintenance.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../../../web/maintenance.js"))}))
        .route("/operations.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../../../web/operations.js"))}))
        .route("/charts.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../../../web/charts.js"))}))
        .route("/video.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],concat!("const wanGraph=",include_str!("../../../examples/video/wan.json"),";",include_str!("../../../web/video.js")))}))
        .route("/explorer.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../../../web/explorer.js"))}))
        .route("/app.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../../../web/app.js"))}))
        .route("/style.css",get(||async{([(header::CONTENT_TYPE,"text/css")],include_str!("../../../web/style.css"))}))
        .layer(middleware::from_fn(crate::maintenance::observe))
        .layer(middleware::map_response(|mut res:Response|async move{
            let h=res.headers_mut();
            h.insert(header::CACHE_CONTROL,header::HeaderValue::from_static("no-store"));
            h.insert(header::CONTENT_SECURITY_POLICY,header::HeaderValue::from_static("default-src 'self'; media-src 'self' blob:; img-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'none'"));
            h.insert(header::X_CONTENT_TYPE_OPTIONS,header::HeaderValue::from_static("nosniff"));
            res
        })).with_state(App{scheduler,client,jobs,workflows,progress:Default::default(),events:tokio::sync::broadcast::channel(128).0})
}

fn command_owner(a: &App, who: &registry::accounts::Identity) -> Result<(), Problem> {
    if who.role != "owner" || who.scope != "session" || !a.scheduler.commands_enabled() {
        return Err(Problem(
            StatusCode::FORBIDDEN,
            "owner_session_and_host_opt_in_required",
        ));
    }
    Ok(())
}
async fn commands(
    State(a): State<App>,
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
) -> Result<Response, Problem> {
    command_owner(&a, &who)?;
    let (revision, commands) = a.scheduler.commands()?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"revision":revision,"commands":commands})),
    )
        .into_response())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandEdit {
    id: String,
    revision: u64,
    #[serde(default)]
    remove: bool,
    profile: Option<registry::Profile>,
}
async fn write_command(
    State(a): State<App>,
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    body: Result<Json<CommandEdit>, axum::extract::rejection::JsonRejection>,
) -> Result<StatusCode, Problem> {
    command_owner(&a, &who)?;
    let Json(edit) = body.map_err(|_| Problem(StatusCode::BAD_REQUEST, "invalid_command"))?;
    if edit.remove == edit.profile.is_some() {
        return Err(Failure::Invalid.into());
    }
    a.scheduler
        .write_command(&edit.id, edit.profile, edit.revision)?;
    Ok(StatusCode::ACCEPTED)
}
