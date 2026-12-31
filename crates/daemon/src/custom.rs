//! Explicitly registered methods and paths only. No spec-provided URLs.
use crate::api::{App, Problem};
use axum::{
    Json,
    body::Bytes,
    extract::{OriginalUri, Path, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use registry::{Backend, Service, contract, contract_input::Auth};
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
    if s.idle.is_some() {
        return Err(Problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "worker_has_no_endpoint",
        ));
    }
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

fn operation<'a>(
    service: &'a Service,
    method: &Method,
    path: &str,
) -> Result<&'a contract::Operation, Problem> {
    service
        .operations
        .iter()
        .filter(|o| o.matches(method.as_str(), path))
        .min_by_key(|o| o.path.matches('{').count())
        .ok_or(Problem(StatusCode::NOT_FOUND, "operation_not_registered"))
}

fn upstream_auth(
    service: &Service,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
) -> Result<Option<(String, header::HeaderValue)>, Problem> {
    let op = operation(service, method, path)?;
    if service.backend == Backend::Mock || op.input.auth.is_empty() {
        return Ok(None);
    }
    let auth = headers.get("x-serveshift-authorization");
    let key = headers.get("x-serveshift-key");
    for option in &op.input.auth {
        let (name, value) = match option {
            Auth::Anonymous if key.is_none() && auth.is_none() => return Ok(None),
            Auth::Header { name } => (name.clone(), key),
            Auth::Basic | Auth::Bearer => {
                let prefix = if *option == Auth::Bearer {
                    "Bearer "
                } else {
                    "Basic "
                };
                (
                    "authorization".into(),
                    auth.filter(|a| {
                        a.to_str()
                            .ok()
                            .is_some_and(|v| v.starts_with(prefix) && v.len() > prefix.len())
                    }),
                )
            }
            _ => continue,
        };
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            let gateway = headers
                .get(header::AUTHORIZATION)
                .and_then(|h| h.to_str().ok())
                .and_then(|s| {
                    s.strip_prefix("Bearer ")
                        .or_else(|| s.strip_prefix("Session "))
                });
            if v.to_str()
                .ok()
                .is_some_and(|s| Some(s.strip_prefix("Bearer ").unwrap_or(s)) == gateway)
            {
                return Err(Problem(StatusCode::BAD_REQUEST, "use_distinct_credentials"));
            }
            let mut v = v.clone();
            v.set_sensitive(true);
            return Ok(Some((name, v)));
        }
    }
    Err(Problem(
        StatusCode::UNAUTHORIZED,
        "upstream_credentials_required",
    ))
}

pub async fn handle(
    axum::Extension(access): axum::Extension<crate::manage::StreamAccess>,
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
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
    // Reject missing credentials before admission, then re-check the leased
    // operation in case the operator edited a cold service concurrently.
    {
        let catalog = app.scheduler.snapshot().catalog;
        let service = catalog
            .services
            .iter()
            .find(|s| s.id == id && s.enabled)
            .ok_or(Problem(StatusCode::NOT_FOUND, "not_found"))?;
        upstream_auth(service, &method, path, &headers)?;
    }
    access.reserve(&who).await?;
    let lease = app.scheduler.route(id, path, method.as_str()).await?;
    let credential = upstream_auth(&lease.service, &method, path, &headers)?;
    access.record(&who, &lease.service.id).await;
    if lease.service.backend == Backend::Mock {
        let op = operation(&lease.service, &method, path)?;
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
    if let Some((name, value)) = credential {
        req = req.header(name, value);
    }
    for name in [header::CONTENT_TYPE, header::ACCEPT] {
        if let Some(v) = headers.get(&name) {
            req = req.header(name, v)
        }
    }
    crate::chat::forward(lease, req).await
}
