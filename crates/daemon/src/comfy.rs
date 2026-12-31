//! Bounded ComfyUI API. Only the reviewed graph can run on the dedicated worker.
use crate::api::{App, Problem};
use axum::{
    Json, Router,
    extract::{Path, Query, State, WebSocketUpgrade, ws::Message},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use registry::{Protocol, jobs::Jobs};
use runtime::Lease;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::{sleep, timeout};

#[derive(Default, Clone)]
pub struct Progress(std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, Value>>>);

pub fn routes() -> Router<App> {
    Router::new()
        .route("/comfy/{service}/workflow", get(workflow))
        .route("/comfy/{service}/prompt", post(prompt))
        .route("/comfy/{service}/queue", get(queue))
        .route("/comfy/{service}/history", get(history))
        .route("/comfy/{service}/history/{id}", get(one))
        .route("/comfy/{service}/view", get(view))
        .route("/comfy/{service}/interrupt", post(interrupt))
        .route("/comfy/{service}/ws", get(events))
}

pub fn template() -> Value {
    serde_json::from_str(include_str!("../../../examples/video/wan.json"))
        .expect("embedded workflow")
}

fn validate(graph: &Value) -> bool {
    let mut expected = template();
    for (node, key) in [
        ("4", "text"),
        ("5", "text"),
        ("6", "width"),
        ("6", "height"),
        ("6", "length"),
        ("8", "seed"),
        ("8", "steps"),
        ("10", "text"),
        ("10", "voice"),
        ("10", "frames"),
    ] {
        expected[node]["inputs"][key] = graph[node]["inputs"][key].clone();
    }
    let latent = &graph["6"]["inputs"];
    let sampler = &graph["8"]["inputs"];
    let speech = &graph["10"]["inputs"];
    let text = |v: &Value, max| {
        v.as_str()
            .is_some_and(|s| s.chars().count() <= max && !s.contains('\0'))
    };
    expected == *graph
        && text(&graph["4"]["inputs"]["text"], 2000)
        && graph["4"]["inputs"]["text"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
        && text(&graph["5"]["inputs"]["text"], 1000)
        && text(&speech["text"], 120)
        && matches!(speech["voice"].as_str(), Some("male" | "female"))
        && speech["frames"] == latent["length"]
        && matches!(
            (latent["width"].as_u64(), latent["height"].as_u64()),
            (Some(416), Some(256)) | (Some(640), Some(352)) | (Some(768), Some(448))
        )
        && latent["length"]
            .as_u64()
            .is_some_and(|n| (17..=121).contains(&n) && n % 4 == 1)
        && sampler["steps"]
            .as_u64()
            .is_some_and(|n| (4..=40).contains(&n))
        && sampler["seed"]
            .as_u64()
            .is_some_and(|n| n <= 9_007_199_254_740_991)
}

fn port(app: &App, service: &str) -> Result<u16, Problem> {
    app.scheduler
        .snapshot()
        .catalog
        .services
        .into_iter()
        .find(|s| s.id == service && s.protocol == Protocol::Comfy && s.enabled)
        .map(|s| s.port)
        .ok_or(missing())
}
fn missing() -> Problem {
    Problem(StatusCode::NOT_FOUND, "not_found")
}
fn upstream() -> Problem {
    Problem(StatusCode::BAD_GATEWAY, "comfy_unavailable")
}
async fn db<T: Send + 'static>(
    app: &App,
    run: impl FnOnce(Jobs) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, Problem> {
    let jobs = app.jobs.clone();
    tokio::task::spawn_blocking(move || run(jobs))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or(Problem(StatusCode::INTERNAL_SERVER_ERROR, "job_storage"))
}
async fn workflow(
    State(app): State<App>,
    Path(service): Path<String>,
) -> Result<Json<Value>, Problem> {
    port(&app, &service)?;
    Ok(Json(json!({"prompt":template()})))
}
async fn prompt(
    State(app): State<App>,
    Path(service): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, Problem> {
    if !validate(&body["prompt"]) {
        return Err(Problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unapproved_workflow",
        ));
    }
    let lease = app
        .scheduler
        .acquire_for(|s| s.id == service && s.protocol == Protocol::Comfy)
        .await?;
    // Once admitted, the task owns the lease independently of the requesting socket.
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let id = uuid::Uuid::new_v4().to_string();
        let key = id.clone();
        let owner = service.clone();
        if let Err(err) = db(&app, move |j| j.start(&owner, &key)).await {
            let _ = tx.send(Err(err));
            return;
        }
        let root = format!("http://127.0.0.1:{}/api", lease.service.port);
        let socket = tokio::spawn(progress(
            app.clone(),
            service.clone(),
            id.clone(),
            lease.service.port,
        ));
        let result = app
            .client
            .post(format!("{root}/prompt"))
            .timeout(Duration::from_secs(30))
            .json(&json!({"prompt_id":id,"client_id":id,"prompt":body["prompt"]}))
            .send()
            .await;
        let rejected = result.as_ref().is_ok_and(|r| r.status().is_client_error());
        let ticket = match result {
            Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
            _ => None,
        };
        let _ = tx.send(match ticket {
            Some(t) if t["prompt_id"] == id => Ok(Json(
                json!({"prompt_id":id,"number":t["number"],"node_errors":{}}),
            )),
            _ => Err(Problem(StatusCode::BAD_GATEWAY, "comfy_submission_failed")),
        });
        let (state, video) = if rejected {
            ("rejected", None)
        } else {
            watch(&app, &lease, &root, &id).await
        };
        socket.abort();
        let _ = socket.await;
        app.progress.0.lock().expect("progress").remove(&id);
        let key = id.clone();
        if db(&app, move |j| j.finish(&key, state, video.as_deref()))
            .await
            .is_err()
        {
            eprintln!("Unable to persist render result");
        }
        let _ = app.events.send((
            service,
            json!({"type":"executing","data":{"node":null,"prompt_id":id,"state":state}}),
        ));
        drop(lease);
    });
    rx.await.map_err(|_| upstream())?
}

async fn progress(app: App, service: String, id: String, port: u16) {
    let url = format!("ws://127.0.0.1:{port}/ws?clientId={id}");
    let Ok((mut ws, _)) = tokio_tungstenite::connect_async(url).await else {
        return;
    };
    while let Some(Ok(msg)) = ws.next().await {
        if !msg.is_text() {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&msg.into_data()) else {
            continue;
        };
        let d = &v["data"];
        if v["type"] == "progress"
            && d["prompt_id"] == id
            && let (Some(value), Some(max)) = (d["value"].as_u64(), d["max"].as_u64())
        {
            let progress = json!({"prompt_id":id,"value":value,"max":max});
            app.progress
                .0
                .lock()
                .expect("progress")
                .insert(id.clone(), progress.clone());
            let _ = app
                .events
                .send((service.clone(), json!({"type":"progress","data":progress})));
        }
    }
}

async fn watch(app: &App, lease: &Lease, root: &str, id: &str) -> (&'static str, Option<Vec<u8>>) {
    let mut absent = 0;
    loop {
        sleep(Duration::from_millis(800)).await;
        if app
            .scheduler
            .snapshot()
            .services
            .iter()
            .any(|s| s.id == lease.service.id && s.state == runtime::State::Error)
        {
            return ("interrupted", None);
        }
        let get = async |path: String| {
            app.client
                .get(format!("{root}/{path}"))
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .json::<Value>()
                .await
                .ok()
        };
        let Some(history) = get(format!("history/{id}")).await else {
            continue;
        };
        if let Some(job) = history.get(id) {
            if job["status"]["completed"] != true {
                if !job["status"]["completed"].is_boolean() {
                    continue;
                }
                if let Some(messages) = job["status"]["messages"].as_array() {
                    for msg in messages {
                        if msg[0] == "execution_interrupted" {
                            return ("interrupted", None);
                        }
                        if msg[1]["node_type"] == "ServeShiftNarration" {
                            return ("narration_error", None);
                        }
                    }
                }
                return ("error", None);
            }
            let Some(file) = job["outputs"]["12"]
                .as_object()
                .and_then(|o| o.values().find_map(|v| v[0]["filename"].as_str()))
            else {
                return ("missing_output", None);
            };
            return match download(app, root, file).await {
                Some(video) => ("success", Some(video)),
                None => ("missing_output", None),
            };
        }
        // An unknown POST outcome is not grounds for releasing the device.
        // Require repeated positive evidence that the dedicated queue is empty.
        if let Some(q) = get("queue".to_string()).await {
            if q["queue_running"] == json!([]) && q["queue_pending"] == json!([]) {
                absent += 1;
                if absent >= 4 {
                    return ("interrupted", None);
                }
            } else {
                absent = 0
            }
        }
    }
}
async fn download(app: &App, root: &str, file: &str) -> Option<Vec<u8>> {
    if !file.ends_with(".mp4") || file.contains(['/', '\\']) {
        return None;
    }
    let mut res = app
        .client
        .get(format!("{root}/view"))
        .query(&[
            ("filename", file),
            ("subfolder", "ServeShiftAI"),
            ("type", "output"),
        ])
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut data = vec![];
    while let Some(part) = res.chunk().await.ok()? {
        if data.len() + part.len() > 32 * 1024 * 1024 {
            return None;
        }
        data.extend_from_slice(&part);
    }
    (data.get(4..8) == Some(b"ftyp")).then_some(data)
}

async fn records(app: App, service: String, id: Option<String>) -> Result<Json<Value>, Problem> {
    port(&app, &service)?;
    let mut result = json!({});
    for job in db(&app, move |j| j.list(&service, id.as_deref())).await? {
        let ok = job.state == "success";
        let key = &job.prompt_id;
        let mut item = json!({"prompt_id":key,"created":job.created,"status":{"status_str":job.state,"completed":ok},"outputs":{}});
        if ok {
            item["outputs"]["12"] =
                json!({"images":[{"filename":format!("{key}.mp4"),"subfolder":"","type":"output"}]})
        }
        if let Some(progress) = app.progress.0.lock().expect("progress").get(key) {
            item["progress"] = progress.clone();
        }
        result[key] = item;
    }
    Ok(Json(result))
}
async fn queue(
    State(app): State<App>,
    Path(service): Path<String>,
) -> Result<Json<Value>, Problem> {
    port(&app, &service)?;
    let waiting = app
        .scheduler
        .snapshot()
        .queue
        .iter()
        .filter(|ticket| ticket.service == service)
        .count();
    let jobs = db(&app, move |j| j.list(&service, None)).await?;
    // Prompt IDs only exist after admission. Never include the upstream graph.
    let running: Vec<_> = jobs
        .iter()
        .filter(|j| j.state == "running")
        .map(|j| json!([0, j.prompt_id, {}, {}, []]))
        .collect();
    Ok(Json(
        json!({"queue_running":running,"queue_pending":[],"gateway_waiting":waiting}),
    ))
}
async fn history(
    State(app): State<App>,
    Path(service): Path<String>,
) -> Result<Json<Value>, Problem> {
    records(app, service, None).await
}
async fn one(
    State(app): State<App>,
    Path((service, id)): Path<(String, String)>,
) -> Result<Json<Value>, Problem> {
    records(app, service, Some(id)).await
}
#[derive(Deserialize)]
struct File {
    filename: String,
}
async fn view(
    State(app): State<App>,
    Path(service): Path<String>,
    Query(file): Query<File>,
) -> Result<Response, Problem> {
    port(&app, &service)?;
    let id = file
        .filename
        .strip_suffix(".mp4")
        .ok_or(missing())?
        .to_string();
    let data = db(&app, move |j| j.video(&service, &id))
        .await?
        .ok_or(missing())?;
    Ok(([(header::CONTENT_TYPE, "video/mp4")], data).into_response())
}
#[derive(Deserialize)]
struct Cancel {
    prompt_id: String,
}
async fn interrupt(
    State(app): State<App>,
    Path(service): Path<String>,
    Json(body): Json<Cancel>,
) -> Result<StatusCode, Problem> {
    let port = port(&app, &service)?;
    let id = body.prompt_id.clone();
    if !db(&app, move |j| j.list(&service, Some(&id)))
        .await?
        .iter()
        .any(|j| j.state == "running")
    {
        return Err(missing());
    }
    app.client
        .post(format!("http://127.0.0.1:{port}/api/interrupt"))
        .json(&json!({"prompt_id":body.prompt_id}))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| upstream())?;
    Ok(StatusCode::ACCEPTED)
}

async fn events(
    State(app): State<App>,
    Path(service): Path<String>,
    ws: WebSocketUpgrade,
) -> Result<Response, Problem> {
    port(&app, &service)?;
    let mut rx = app.events.subscribe();
    Ok(ws.max_message_size(4096).on_upgrade(move|mut socket|async move{
        loop{
            tokio::select! {
                msg=socket.recv()=>if !matches!(msg,Some(Ok(Message::Ping(_)|Message::Pong(_)))){break},
                event=rx.recv()=>{
                    let Ok((owner,event))=event else{break};
                    if owner==service && !matches!(timeout(Duration::from_secs(5),socket.send(Message::Text(event.to_string().into()))).await,Ok(Ok(()))){break}
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_graph() {
        assert!(validate(&template()));
        for path in [
            "/12/inputs/filename_prefix",
            "/1/class_type",
            "/6/inputs/length",
            "/8/inputs/steps",
            "/10/inputs/voice",
        ] {
            let mut g = template();
            *g.pointer_mut(path).unwrap() = json!("../file");
            assert!(!validate(&g));
        }
    }
}
