use crate::api::{App, Problem};
use axum::{
    Json,
    body::Body,
    extract::{State, rejection::JsonRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::StreamExt;
use registry::workflows::OutputFormat;
use registry::{Backend, Protocol};
use runtime::Lease;
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn valid_speech(payload: &Value) -> bool {
    payload["input"]
        .as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 4096 && !s.contains('\0'))
        && payload["voice"]
            .as_str()
            .is_some_and(|v| !v.trim().is_empty() && v.len() <= 64 && !v.contains('\0'))
        && payload.get("response_format").is_none_or(|v| {
            matches!(
                v.as_str(),
                Some("wav" | "mp3" | "opus" | "aac" | "flac" | "pcm")
            )
        })
        && payload.get("speed").is_none_or(|v| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && (0.25..=4.0).contains(&n))
        })
        && payload.get("stream").is_none()
}

fn valid_image_data_uri(value: &Value) -> bool {
    let Some(raw) = value.as_str() else {
        return false;
    };
    let Some((prefix, body)) = raw.split_once(";base64,") else {
        return false;
    };
    let format = match prefix {
        "data:image/png" => OutputFormat::Png,
        "data:image/jpg" | "data:image/jpeg" => OutputFormat::Jpeg,
        "data:image/webp" => OutputFormat::Webp,
        _ => return false,
    };
    // Validate transport and signature before requesting a GPU. The detector
    // owns the full decode, dimensions and image-specific validation.
    STANDARD
        .decode(body)
        .is_ok_and(|bytes| format.matches_magic(&bytes))
}

fn valid_detection(payload: &Value) -> bool {
    valid_image_data_uri(&payload["image"])
        && payload.get("threshold").is_none_or(|v| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
        })
        && payload
            .get("max_detections")
            .is_none_or(|v| v.as_u64().is_some_and(|n| (1..=500).contains(&n)))
        && payload.get("labels").is_none_or(|v| {
            v.as_array().is_some_and(|arr| {
                (1..=128).contains(&arr.len())
                    && arr.iter().all(|item| {
                        item.as_str().is_some_and(|s| {
                            !s.trim().is_empty() && s.len() <= 64 && !s.contains('\0')
                        })
                    })
            })
        })
        && payload.get("stream").is_none()
}

pub async fn handle(
    axum::Extension(access): axum::Extension<crate::manage::StreamAccess>,
    axum::Extension(who): axum::Extension<registry::accounts::Identity>,
    State(app): State<App>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    input: Result<Json<Value>, JsonRejection>,
) -> Result<Response, Problem> {
    let path = uri.path();
    let Json(mut payload) = input.map_err(|e| Problem(e.status(), "invalid_json"))?;
    let input = &payload["input"];
    let (valid, error) = match path {
        "/v1/embeddings" => (
            (input.is_string() || input.as_array().is_some_and(|v| !v.is_empty()))
                && payload.get("stream").is_none(),
            "invalid_embedding_request",
        ),
        "/v1/responses" => (
            (input.is_string() || input.is_array())
                && ["background", "store"]
                    .iter()
                    .all(|k| payload.get(k).is_none_or(|x| x == false))
                && payload.get("previous_response_id").is_none(),
            "invalid_stateless_response_request",
        ),
        "/v1/audio/speech" => (valid_speech(&payload), "invalid_speech_request"),
        "/v1/detections" => (valid_detection(&payload), "invalid_detection_request"),
        _ => (
            payload["messages"]
                .as_array()
                .is_some_and(|m| !m.is_empty()),
            "invalid_chat_request",
        ),
    };
    let bad = Problem(StatusCode::BAD_REQUEST, error);
    if !valid || payload.get("stream").is_some_and(|v| !v.is_boolean()) {
        return Err(bad);
    }
    if path == "/v1/responses" {
        payload["store"] = json!(false);
    }
    let alias = payload["model"].as_str().ok_or(bad)?.to_string();
    let matches = |s: &registry::Service| {
        s.enabled
            && who.allows(&s.id)
            && s.aliases.contains(&alias)
            && match path {
                "/v1/embeddings" => s.protocol == Protocol::Embeddings,
                "/v1/responses" => s.protocol == Protocol::ChatResponses,
                "/v1/audio/speech" => s.protocol == Protocol::Speech,
                "/v1/detections" => s.protocol == Protocol::Detection,
                _ => matches!(s.protocol, Protocol::Chat | Protocol::ChatResponses),
            }
    };
    if !app
        .scheduler
        .snapshot()
        .catalog
        .services
        .iter()
        .any(matches)
    {
        return Err(Problem(StatusCode::NOT_FOUND, "not_found"));
    }
    access.reserve(&who).await?;
    let lease = app.scheduler.acquire_for(matches).await?;
    access.record(&who, &lease.service.id).await;
    if lease.service.backend == Backend::Mock {
        return Ok(mock(lease, alias, payload["stream"] == true));
    }
    let url = format!("http://127.0.0.1:{}{path}", lease.service.port);
    payload["model"] = Value::String(lease.service.model.clone());
    forward(lease, app.client.post(url).json(&payload)).await
}

pub async fn forward(lease: Lease, upstream: reqwest::RequestBuilder) -> Result<Response, Problem> {
    let upstream = upstream
        .send()
        .await
        .map_err(|_| Problem(StatusCode::BAD_GATEWAY, "upstream_unavailable"))?;
    let status = upstream.status();
    if status.is_redirection() {
        return Err(Problem(StatusCode::BAD_GATEWAY, "redirect_refused"));
    }
    let mime = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mime = match mime.split(';').next().unwrap_or("").trim() {
        "text/event-stream" => "text/event-stream",
        "application/json" => "application/json",
        "audio/wav" | "audio/x-wav" => "audio/wav",
        "audio/mpeg" => "audio/mpeg",
        "audio/ogg" => "audio/ogg",
        "audio/opus" => "audio/opus",
        "audio/aac" => "audio/aac",
        "audio/flac" => "audio/flac",
        "audio/pcm" => "audio/pcm",
        _ => "application/octet-stream",
    };
    let body = async_stream::stream! {
        let _lease=lease;
        let mut stream=upstream.bytes_stream();
        while let Some(part)=stream.next().await{yield part;}
    };
    Ok((
        status,
        [(header::CONTENT_TYPE, mime)],
        Body::from_stream(body),
    )
        .into_response())
}

fn mock(lease: Lease, model: String, stream: bool) -> Response {
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let id = format!("chatcmpl-mock-{}", created.as_nanos());
    let created = created.as_secs();
    let message = "Synthetic response from the local mock.";
    if !stream {
        return Json(json!({"id":id,"object":"chat.completion","created":created,"model":model,
          "choices":[{"index":0,"message":{"role":"assistant","content":message},"finish_reason":"stop"}]})).into_response();
    }
    let chunks = async_stream::stream! {
        let _lease=lease;
        for (delta,reason) in [(json!({"role":"assistant"}),None),(json!({"content":message}),None),(json!({}),Some("stop"))]{
            let item=json!({"id":id,"object":"chat.completion.chunk","created":created,"model":model,"choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
            yield Ok::<_,Infallible>(format!("data: {item}\n\n"));
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        yield Ok("data: [DONE]\n\n".to_string());
    };
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        Body::from_stream(chunks),
    )
        .into_response()
}
