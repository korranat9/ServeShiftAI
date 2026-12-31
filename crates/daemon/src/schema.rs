//! OpenAPI descriptions for published gateway URLs. No private upstream URLs.
use crate::api::{App, Problem};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use registry::{Backend, Service, contract_input::Auth};
use serde_json::{Value, json};

pub async fn published(State(app): State<App>) -> Json<Value> {
    let mut all = app.scheduler.snapshot().catalog.services;
    all.retain(|s| s.enabled && s.idle.is_none());
    Json(describe(&all))
}
pub async fn single(
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let s = app
        .scheduler
        .snapshot()
        .catalog
        .services
        .into_iter()
        .find(|s| s.id == id && s.idle.is_none())
        .ok_or(Problem(StatusCode::NOT_FOUND, "no_api"))?;
    Ok(Json(describe(&[s])))
}

fn describe(services: &[Service]) -> Value {
    let mut doc = json!({
        "openapi":"3.0.3","info":{"title":"ServeShiftAI","version":env!("CARGO_PKG_VERSION")},
        "servers":[{"url":"/"}],"paths":{},
        "components":{"securitySchemes":{"Gateway":{"type":"http","scheme":"bearer",
            "description":"Inference token. Use a separate credential for the upstream."}}},
        "security":[{"Gateway":[]}]
    });
    let aliases: Vec<_> = services.iter().flat_map(|s| &s.aliases).collect();
    if let Some(first) = aliases.first() {
        doc["paths"]["/v1/models"] = json!({"get":{"summary":"List enabled model aliases","responses":{"200":{"description":"Model list"}}}});
        doc["paths"]["/v1/chat/completions"] = json!({"post":{
            "summary":"Chat with a model","requestBody":{"required":true,"content":{"application/json":{
                "schema":{"type":"object","required":["model","messages"],"properties":{
                    "model":{"type":"string","enum":aliases},
                    "messages":{"type":"array","items":{"type":"object","properties":{"role":{"type":"string"},"content":{"type":"string"}}}},
                    "stream":{"type":"boolean","default":false}}},
                "example":{"model":first,"messages":[{"role":"user","content":"Hello!"}],"stream":false}}}},
            "responses":{"200":{"description":"Chat completion or event stream","content":{"application/json":{},"text/event-stream":{}}}}
        }});
    }
    for s in services {
        for op in &s.operations {
            let path = format!("/services/{}{}", s.id, op.path);
            let mut params = vec![];
            for part in op.path.split('/').filter(|x| x.starts_with('{')) {
                let name = &part[1..part.len() - 1];
                if !params.iter().any(|p: &Value| p["name"] == name) {
                    params.push(
                        json!({"name":name,"in":"path","required":true,"schema":{"type":"string"}}),
                    );
                }
            }
            for q in &op.input.query {
                params.push(json!({"name":q.name,"in":"query","required":q.required,"schema":{"type":"string"},"example":q.example}));
            }
            let mut operation = json!({"summary":op.input.summary,"tags":[s.id],"parameters":params,
                "responses":{(op.status.to_string()):{"description":"Success"}}});
            if !matches!(op.status, 204 | 205) {
                operation["responses"][op.status.to_string()]["content"] =
                    json!({"application/json":{"example":op.example}});
            }
            if matches!(op.method.as_str(), "POST" | "PUT" | "PATCH") {
                operation["requestBody"] = json!({"content":{"application/json":{"example":op.input.body.clone().unwrap_or_else(||json!({}))}}});
            }
            if s.backend != Backend::Mock && !op.input.auth.is_empty() {
                let mut options = vec![];
                for auth in &op.input.auth {
                    let (key, description) = match auth {
                        Auth::Bearer => (
                            "UpstreamBearer",
                            "Use Bearer followed by the upstream token",
                        ),
                        Auth::Basic => (
                            "UpstreamBasic",
                            "Use Basic followed by base64 username and password",
                        ),
                        Auth::Header { .. } => ("UpstreamKey", "Upstream API key"),
                        Auth::Anonymous => {
                            options.push(json!({"Gateway":[]}));
                            continue;
                        }
                        Auth::Unsupported => continue,
                    };
                    let header = if key == "UpstreamKey" {
                        "X-ServeShift-Key"
                    } else {
                        "X-ServeShift-Authorization"
                    };
                    doc["components"]["securitySchemes"][key] = json!({"type":"apiKey","in":"header","name":header,"description":description});
                    options.push(json!({"Gateway":[],(key):[]}));
                }
                if options.is_empty() {
                    operation["description"] =
                        json!("Unsupported upstream authentication. Forwarding is disabled.");
                } else {
                    operation["security"] = Value::Array(options);
                }
            }
            doc["paths"][path][op.method.to_lowercase()] = operation;
        }
    }
    doc
}
