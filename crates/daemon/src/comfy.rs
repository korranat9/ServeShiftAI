//! Bounded ComfyUI API. Only operator-reviewed workflows can run on the dedicated worker.
use crate::api::{App, Problem};
use axum::{
    Json, Router,
    extract::{Path, Query, State, WebSocketUpgrade, ws::Message},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use registry::{
    Protocol,
    jobs::{DeleteResult, Jobs},
    workflows::{Workflow, ext_for_mime},
};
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
        .route("/comfy/{service}/history/{id}", get(one).delete(remove))
        .route("/comfy/{service}/view", get(view))
        .route("/comfy/{service}/interrupt", post(interrupt))
        .route("/comfy/{service}/ws", get(events))
}

pub fn template() -> Value {
    serde_json::from_str(include_str!("../../../examples/video/wan.json"))
        .expect("embedded workflow")
}

pub fn builtin_wan() -> Workflow {
    Workflow::builtin_wan(template())
}

pub fn workflow_for(app: &App, service: &str) -> Workflow {
    app.workflows
        .get(service)
        .cloned()
        .unwrap_or_else(builtin_wan)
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
    let wf = workflow_for(&app, &service);
    Ok(Json(json!({"prompt": wf.graph, "workflow": wf.summary(),
        "builtin_wan": !app.workflows.contains_key(&service)})))
}
async fn prompt(
    axum::Extension(access): axum::Extension<crate::manage::StreamAccess>,
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(app): State<App>,
    Path(service): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, Problem> {
    let wf = workflow_for(&app, &service);
    if !wf.validate_graph(&body["prompt"]) {
        return Err(Problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unapproved_workflow",
        ));
    }
    port(&app, &service)?;
    access.reserve(&who).await?;
    let lease = app
        .scheduler
        .acquire_for(|s| s.id == service && s.protocol == Protocol::Comfy)
        .await?;
    access.record(&who, &lease.service.id).await;
    let service = who.partition(&service);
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
        let (state, media) = if rejected {
            ("rejected".to_string(), None)
        } else {
            watch(&app, &lease, &wf, &root, &id).await
        };
        socket.abort();
        let _ = socket.await;
        app.progress.0.lock().expect("progress").remove(&id);
        let key = id.clone();
        let persisted = db(&app, move |j| {
            j.finish(
                &key,
                &state,
                media
                    .as_ref()
                    .map(|(bytes, mime)| (bytes.as_slice(), *mime)),
            )
        })
        .await;
        let state = match persisted {
            Ok(state) => state,
            Err(_) => {
                eprintln!("Unable to persist render result");
                let key = id.clone();
                // A smaller metadata-only update can still succeed on a full volume.
                db(&app, move |j| j.finish(&key, "storage_error", None))
                    .await
                    .unwrap_or_else(|_| "storage_error".into())
            }
        };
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

async fn watch(
    app: &App,
    lease: &Lease,
    wf: &Workflow,
    root: &str,
    id: &str,
) -> (String, Option<(Vec<u8>, &'static str)>) {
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
            return ("interrupted".into(), None);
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
                            return ("interrupted".into(), None);
                        }
                        if let Some(node_type) = msg[1]["node_type"].as_str()
                            && let Some(code) = wf.error_nodes.get(node_type)
                        {
                            return (code.clone(), None);
                        }
                    }
                }
                return ("error".into(), None);
            }
            let Some((file, subfolder)) =
                job["outputs"][&wf.output.node].as_object().and_then(|o| {
                    o.values().find_map(|v| {
                        let entry = v.as_array()?.first()?;
                        let name = entry["filename"].as_str()?;
                        let sub = entry["subfolder"].as_str();
                        Some((name, sub))
                    })
                })
            else {
                return ("missing_output".into(), None);
            };
            if let Some(sub) = subfolder
                && sub != wf.output.subfolder
            {
                return ("missing_output".into(), None);
            }
            return match download(app, root, wf, file).await {
                Some(media) => ("success".into(), Some(media)),
                None => ("missing_output".into(), None),
            };
        }
        // An unknown POST outcome is not grounds for releasing the device.
        // Require repeated positive evidence that the dedicated queue is empty.
        if let Some(q) = get("queue".to_string()).await {
            if q["queue_running"] == json!([]) && q["queue_pending"] == json!([]) {
                absent += 1;
                if absent >= 4 {
                    return ("interrupted".into(), None);
                }
            } else {
                absent = 0
            }
        }
    }
}

async fn download(
    app: &App,
    root: &str,
    wf: &Workflow,
    file: &str,
) -> Option<(Vec<u8>, &'static str)> {
    if !wf.output.format.matches_filename(file) {
        return None;
    }
    let mut res = app
        .client
        .get(format!("{root}/view"))
        .query(&[
            ("filename", file),
            ("subfolder", wf.output.subfolder.as_str()),
            ("type", "output"),
        ])
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let limit = wf.max_bytes();
    let mut data = vec![];
    while let Some(part) = res.chunk().await.ok()? {
        if data.len() + part.len() > limit {
            return None;
        }
        data.extend_from_slice(&part);
    }
    wf.output
        .format
        .matches_magic(&data)
        .then_some((data, wf.output.format.mime()))
}

async fn records(
    who: registry::accounts::Identity,
    app: App,
    service: String,
    id: Option<String>,
) -> Result<Json<Value>, Problem> {
    port(&app, &service)?;
    let wf = workflow_for(&app, &service);
    let service = who.partition(&service);
    let mut result = json!({});
    for job in db(&app, move |j| j.list(&service, id.as_deref())).await? {
        let ok = job.state == "success";
        let key = &job.prompt_id;
        let ext = ext_for_mime(&job.mime);
        let mut item = json!({
            "prompt_id": key,
            "created": job.created,
            "status": {
                "status_str": job.state,
                "completed": ok,
                "content_type": job.mime,
                "size_bytes": job.size_bytes
            },
            "outputs": {}
        });
        if ok {
            item["outputs"][&wf.output.node] = json!({
                "images": [{"filename": format!("{key}.{ext}"), "subfolder": "", "type": "output"}]
            });
        }
        if let Some(progress) = app.progress.0.lock().expect("progress").get(key) {
            item["progress"] = progress.clone();
        }
        result[key] = item;
    }
    Ok(Json(result))
}
async fn queue(
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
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
    let owner = who.partition(&service);
    let (jobs, archive) = db(&app, move |j| Ok((j.list(&owner, None)?, j.stats(&owner)?))).await?;
    // Prompt IDs only exist after admission. Never include the upstream graph.
    let running: Vec<_> = jobs
        .iter()
        .filter(|j| j.state == "running")
        .map(|j| json!([0, j.prompt_id, {}, {}, []]))
        .collect();
    Ok(Json(json!({
        "queue_running": running,
        "queue_pending": [],
        "gateway_waiting": waiting,
        "archive": archive
    })))
}
async fn history(
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(app): State<App>,
    Path(service): Path<String>,
) -> Result<Json<Value>, Problem> {
    records(who, app, service, None).await
}
async fn one(
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(app): State<App>,
    Path((service, id)): Path<(String, String)>,
) -> Result<Json<Value>, Problem> {
    records(who, app, service, Some(id)).await
}
async fn remove(
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(app): State<App>,
    Path((service, id)): Path<(String, String)>,
) -> Result<StatusCode, Problem> {
    port(&app, &service)?;
    let service = who.partition(&service);
    match db(&app, move |j| j.delete(&service, &id)).await? {
        DeleteResult::Deleted => Ok(StatusCode::NO_CONTENT),
        DeleteResult::Running => Err(Problem(StatusCode::CONFLICT, "render_running")),
        DeleteResult::NotFound => Err(missing()),
    }
}
#[derive(Deserialize)]
struct File {
    filename: String,
}
async fn view(
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(app): State<App>,
    Path(service): Path<String>,
    Query(file): Query<File>,
) -> Result<Response, Problem> {
    port(&app, &service)?;
    let (id, ext) = file.filename.rsplit_once('.').ok_or(missing())?;
    let id = id.to_string();
    let ext = ext.to_ascii_lowercase();
    let service = who.partition(&service);
    let (data, mime) = db(&app, move |j| j.media(&service, &id))
        .await?
        .ok_or(missing())?;
    if ext != ext_for_mime(&mime) {
        return Err(missing());
    }
    Ok(([(header::CONTENT_TYPE, mime)], data).into_response())
}
#[derive(Deserialize)]
struct Cancel {
    prompt_id: String,
}
async fn interrupt(
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(app): State<App>,
    Path(service): Path<String>,
    Json(body): Json<Cancel>,
) -> Result<StatusCode, Problem> {
    let port = port(&app, &service)?;
    let service = who.partition(&service);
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
    axum::Extension(access): axum::Extension<crate::manage::StreamAccess>,
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(app): State<App>,
    Path(service): Path<String>,
    ws: WebSocketUpgrade,
) -> Result<Response, Problem> {
    port(&app, &service)?;
    let partition = who.partition(&service);
    let mut rx = app.events.subscribe();
    Ok(ws.max_message_size(4096).on_upgrade(move|mut socket|async move{
        loop{
            tokio::select! {
                msg=socket.recv()=>if !matches!(msg,Some(Ok(Message::Ping(_)|Message::Pong(_)))){break},
                event=rx.recv()=>{
                    let Ok((owner,event))=event else{break};
                    if owner!=partition{continue}
                    if !access.valid(&who.uid,&service).await{break}
                    if !matches!(timeout(Duration::from_secs(5),socket.send(Message::Text(event.to_string().into()))).await,Ok(Ok(()))){break}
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
        let wf = builtin_wan();
        wf.validate_spec().unwrap();
        assert!(wf.validate_graph(&template()));
        for path in [
            "/12/inputs/filename_prefix",
            "/1/class_type",
            "/6/inputs/length",
            "/8/inputs/steps",
            "/10/inputs/voice",
        ] {
            let mut g = template();
            *g.pointer_mut(path).unwrap() = json!("../file");
            assert!(!wf.validate_graph(&g));
        }
    }
}
