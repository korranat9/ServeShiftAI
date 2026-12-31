//! Explicitly registered methods and paths only. No spec-provided URLs.
use crate::api::{App, Problem};
use axum::{
    Json,
    body::Bytes,
    extract::{OriginalUri, Path, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use registry::{Backend, contract};
use serde_json::{Value, json};
use std::time::Duration;

pub async fn preview(input: String) -> Result<Json<Vec<contract::Operation>>, Problem> {
    let result = tokio::task::spawn_blocking(move || contract::compile(&input)).await;
    Ok(Json(result.ok().and_then(|v| v.ok()).ok_or(Problem(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_or_unsupported_spec",
    ))?))
}
pub async fn probe(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>, Problem> {
    let s = app
        .scheduler
        .snapshot()
        .catalog
        .services
        .into_iter()
        .find(|s| s.id == id)
        .ok_or(Problem(StatusCode::NOT_FOUND, "not_found"))?;
    if s.backend == Backend::Mock {
        return Ok(Json(json!({"ready":true,"synthetic":true})));
    }
    let url = format!("http://127.0.0.1:{}{}", s.port, s.readiness);
    let ready = app
        .client
        .get(url)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success());
    Ok(Json(json!({"ready":ready,"synthetic":false})))
}

pub async fn handle(
    State(app): State<App>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    let missing = Problem(StatusCode::NOT_FOUND, "operation_not_registered");
    let path = uri
        .path()
        .strip_prefix("/services/")
        .ok_or(Problem(StatusCode::NOT_FOUND, "not_found"))?;
    let (id, _) = path.split_once('/').ok_or(missing)?;
    let path = &path[id.len()..];
    let lease = app.scheduler.route(id, path, method.as_str()).await?;
    if lease.service.backend == Backend::Mock {
        let op = lease
            .service
            .operations
            .iter()
            .filter(|o| o.matches(method.as_str(), path))
            .min_by_key(|o| o.path.matches('{').count())
            .ok_or(Problem(StatusCode::NOT_FOUND, "not_found"))?;
        let code = StatusCode::from_u16(op.status)
            .map_err(|_| Problem(StatusCode::INTERNAL_SERVER_ERROR, "invalid_status"))?;
        return Ok(if matches!(op.status, 204 | 205) {
            code.into_response()
        } else {
            (code, Json(op.example.clone())).into_response()
        });
    }
    let mut url = format!("http://127.0.0.1:{}{}", lease.service.port, path);
    if let Some(query) = uri.query() {
        url.push('?');
        url.push_str(query);
    }
    let mut req = app.client.request(method, url).body(body);
    for name in [header::CONTENT_TYPE, header::ACCEPT] {
        if let Some(v) = headers.get(&name) {
            req = req.header(name, v)
        }
    }
    crate::chat::forward(lease, req).await
}
