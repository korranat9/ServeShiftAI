//! A fixed helper handles systemd jobs. Clients never supply paths or commands.
use crate::api::{App, Problem};
use axum::{
    Extension, Json,
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use registry::accounts::Identity;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::RwLock;

static LOCK: LazyLock<Arc<RwLock<()>>> = LazyLock::new(Default::default);
static EVENTS: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());
const BUSY: Problem = Problem(StatusCode::CONFLICT, "maintenance_busy");

pub async fn observe(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if path == "/health" || path == "/admin/maintenance" {
        return next.run(req).await;
    }
    let Ok(_guard) = LOCK.try_read() else {
        return BUSY.into_response();
    };
    let method = req.method().clone();
    let route = req
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(|p| p.as_str().to_owned());
    let log = path.starts_with("/admin/")
        || path.starts_with("/auth/")
        || path.starts_with("/v1/")
        || path.starts_with("/services/")
        || path.starts_with("/comfy/");
    let response = next.run(req).await;
    if log
        && (method != "GET" || !response.status().is_success())
        && let Some(route) = route
    {
        event(&route, response.status().as_u16());
    }
    response
}
fn event(action: &str, status: u16) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut events = EVENTS.lock().unwrap();
    events.push_front(json!({"time":now,"action":action,"status":status}));
    events.truncate(300);
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    action: String,
    #[serde(default)]
    target: String,
}
pub async fn handle(
    State(app): State<App>,
    Extension(who): Extension<Identity>,
    Json(cmd): Json<Command>,
) -> Result<Json<Value>, Problem> {
    if who.role != "owner" || who.scope != "session" {
        return Err(Problem(StatusCode::FORBIDDEN, "owner_session_required"));
    }
    let version = env!("CARGO_PKG_VERSION");
    let managed =
        std::env::var("SERVESHIFTAI_MANAGED").as_deref() == Ok("1") && cfg!(target_os = "linux");
    if cmd.action == "logs" {
        return Ok(Json(
            json!({"version":version,"managed":managed,"events":*EVENTS.lock().unwrap()}),
        ));
    }
    if !managed {
        return Err(Problem(StatusCode::FORBIDDEN, "managed_install_required"));
    }
    let disruptive = matches!(cmd.action.as_str(), "restore" | "install");
    if !matches!(
        cmd.action.as_str(),
        "list" | "backup" | "restore" | "check" | "install"
    ) || cmd.target.len() > 64
        || !cmd
            .target
            .bytes()
            .all(|c| c.is_ascii_digit() || b".TZ".contains(&c))
        || disruptive == cmd.target.is_empty()
    {
        return Err(Problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_operation",
        ));
    }
    let guard = if disruptive {
        let guard = LOCK.clone().try_write_owned().map_err(|_| BUSY)?;
        let s = app.scheduler.snapshot();
        if !s.queue.is_empty()
            || s.services.iter().any(|v| {
                v.active > 0
                    || v.pinned
                    || !matches!(v.state, runtime::State::Cold | runtime::State::Error)
            })
        {
            return Err(BUSY);
        }
        Some(guard)
    } else {
        None
    };
    let home = std::env::var_os("HOME").ok_or(BUSY)?;
    let helper = std::path::PathBuf::from(home).join(".local/share/serveshiftai/maintenance.py");
    const FAILED: Problem = Problem(StatusCode::BAD_GATEWAY, "maintenance_failed");
    let action = cmd.action;
    let status = helper.with_file_name("job.json");
    let mut command = tokio::process::Command::new("/usr/bin/python3");
    command
        .arg("-I")
        .arg(helper)
        .arg(&action)
        .arg(&cmd.target)
        .arg(version)
        .kill_on_drop(true);
    let output = command.output().await.map_err(|_| FAILED)?;
    event(&action, if output.status.success() { 200 } else { 502 });
    if !output.status.success() {
        return Err(FAILED);
    }
    let result = serde_json::from_slice(&output.stdout).map_err(|_| FAILED)?;
    if let Some(guard) = guard {
        tokio::spawn(async move {
            // Release the gate on a failed preflight. Successful jobs replace this process.
            for _ in 0..300 {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let path = status.clone();
                let done = tokio::task::spawn_blocking(move || {
                    std::fs::read(path)
                        .ok()
                        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                        .is_some_and(|job| job["result"] != "scheduled")
                })
                .await
                .unwrap_or(false);
                if done {
                    break;
                }
            }
            drop(guard);
        });
    }
    Ok(Json(result))
}
