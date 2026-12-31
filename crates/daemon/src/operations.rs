use crate::api::{App, Problem};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};
use registry::accounts::{Accounts, Rules, Sample};
use runtime::Scheduler;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn monitor(db: Accounts, scheduler: Scheduler) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        loop {
            let snapshot = scheduler.snapshot();
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let gpus = snapshot
                .host
                .filter(|h| now.abs_diff(h.sampled_ms) < 30000)
                .and_then(|h| h.gpus)
                .unwrap_or_default()
                .into_iter()
                .filter(|g| g.total_mib > 0)
                .map(|g| Sample {
                    id: g.id,
                    name: g.name,
                    temp: g.temperature,
                    load: g.utilization,
                    watts: g.watts,
                    vram: 100. * f64::from(g.total_mib.saturating_sub(g.free_mib))
                        / f64::from(g.total_mib),
                })
                .collect();
            let errors = snapshot
                .services
                .into_iter()
                .filter(|s| matches!(s.state, runtime::State::Error))
                .map(|s| s.id)
                .collect();
            let store = db.clone();
            if !matches!(
                tokio::task::spawn_blocking(move || store.sample(gpus, errors)).await,
                Ok(Ok(()))
            ) {
                eprintln!("Could not store monitoring sample");
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    name: String,
    daily: u32,
    rpm: u32,
}
#[derive(Deserialize)]
struct Range {
    hours: u32,
}
#[derive(Deserialize)]
struct Ack {
    through: i64,
}
async fn run(
    f: impl FnOnce() -> anyhow::Result<Value> + Send + 'static,
) -> Result<Json<Value>, Problem> {
    tokio::task::spawn_blocking(f)
        .await
        .ok()
        .and_then(Result::ok)
        .map(Json)
        .ok_or(Problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "operations_storage",
        ))
}
fn invalid() -> Problem {
    Problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_policy")
}
pub fn routes(db: Accounts) -> Router<App> {
    Router::new()
        .route(
            "/admin/limits",
            get(|State(db): State<Accounts>| async move { run(move || db.limits()).await }).post(
                |State(db): State<Accounts>, Json(l): Json<Limits>| async move {
                    if l.daily > 10000000 || l.rpm > 60000 {
                        return Err(invalid());
                    }
                    run(move || {
                        db.set_limits(&l.name, l.daily, l.rpm)?;
                        Ok(json!({"ok":true}))
                    })
                    .await
                },
            ),
        )
        .route(
            "/admin/gpu-history",
            get(
                |State(db): State<Accounts>, Query(q): Query<Range>| async move {
                    if !matches!(q.hours, 1 | 24 | 168) {
                        return Err(invalid());
                    }
                    run(move || db.history(q.hours)).await
                },
            ),
        )
        .route(
            "/admin/alerts",
            get(|State(db): State<Accounts>| async move { run(move || db.alerts()).await }).post(
                |State(db): State<Accounts>, Json(r): Json<Rules>| async move {
                    if r.temperature > 120 || r.vram > 100 {
                        return Err(invalid());
                    }
                    run(move || {
                        db.set_rules(r)?;
                        Ok(json!({"ok":true}))
                    })
                    .await
                },
            ),
        )
        .route(
            "/admin/alerts/ack",
            post(
                |State(db): State<Accounts>, Json(a): Json<Ack>| async move {
                    run(move || {
                        db.acknowledge(a.through)?;
                        Ok(json!({"ok":true}))
                    })
                    .await
                },
            ),
        )
        .with_state(db)
}
