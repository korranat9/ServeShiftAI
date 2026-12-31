//! Compile a small, deterministic subset of OpenAPI into explicit route grants.
//! No network references, server URLs, credentials or executable extensions.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const VERBS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub example: Value,
    #[serde(default)]
    pub input: crate::contract_input::Input,
}

fn segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.~".contains(&c))
}
fn param(s: &str) -> bool {
    s.strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .is_some_and(segment)
}
impl Operation {
    pub fn matches(&self, method: &str, path: &str) -> bool {
        if self.method != method || !path.starts_with('/') || path.len() > 512 {
            return false;
        }
        if path == "/" {
            return self.path == "/";
        }
        let mut actual = path[1..].split('/');
        for expected in self.path[1..].split('/') {
            let Some(part) = actual.next() else {
                return false;
            };
            if !segment(part) || (!param(expected) && part != expected) {
                return false;
            }
        }
        actual.next().is_none()
    }
}
pub fn validate(ops: &[Operation]) -> Result<()> {
    ensure!(ops.len() <= 64, "too many operations");
    let mut keys = BTreeSet::new();
    for op in ops {
        op.input.validate()?;
        ensure!(
            VERBS.iter().any(|m| m.to_ascii_uppercase() == op.method),
            "unsupported method"
        );
        ensure!(
            op.path.starts_with('/')
                && op.path.len() <= 512
                && (op.path == "/" || op.path[1..].split('/').all(|p| segment(p) || param(p))),
            "invalid path template"
        );
        ensure!(
            (200..300).contains(&op.status) && serde_json::to_vec(&op.example)?.len() <= 16384,
            "invalid status or oversized example"
        );
        let shape = op
            .path
            .split('/')
            .map(|s| if param(s) { "{}" } else { s })
            .collect::<Vec<_>>();
        ensure!(keys.insert((&op.method, shape)), "ambiguous template");
    }
    Ok(())
}

pub(super) fn deref<'a>(doc: &'a Value, mut schema: &'a Value) -> Result<&'a Value> {
    for _ in 0..12 {
        let Some(reference) = schema.get("$ref") else {
            return Ok(schema);
        };
        let ptr = reference
            .as_str()
            .and_then(|s| s.strip_prefix('#'))
            .filter(|p| p.starts_with('/'))
            .context("only local references are supported")?;
        schema = doc.pointer(ptr).context("missing schema")?;
    }
    anyhow::bail!("cyclic reference")
}

pub(super) fn sample(
    doc: &Value,
    schema: &Value,
    depth: u8,
    remaining: &mut usize,
) -> Result<Value> {
    ensure!(depth < 10 && *remaining > 0, "schema complexity limit");
    *remaining -= 1;
    let schema = deref(doc, schema)?;
    if let Some(v) = schema
        .get("example")
        .or_else(|| schema.get("default"))
        .or_else(|| schema["enum"].get(0))
    {
        return Ok(v.clone());
    }
    if let Some(props) = schema["properties"].as_object() {
        let mut out = serde_json::Map::new();
        for (k, p) in props {
            out.insert(k.clone(), sample(doc, p, depth + 1, remaining)?);
        }
        return Ok(Value::Object(out));
    }
    Ok(match schema["type"].as_str() {
        Some("array") => json!([sample(doc, &schema["items"], depth + 1, remaining)?]),
        Some("string") => json!("example"),
        Some("integer" | "number") => json!(0),
        Some("boolean") => json!(false),
        _ => json!({}),
    })
}

pub fn compile(input: &str) -> Result<Vec<Operation>> {
    ensure!(input.len() <= 512 * 1024, "spec exceeds 512 KiB");
    let doc: Value = if input.trim_start().starts_with('{') {
        serde_json::from_str(input)?
    } else {
        serde_yaml_ng::from_str(input)?
    };
    let swagger = doc["swagger"] == "2.0";
    ensure!(
        swagger
            || doc["openapi"]
                .as_str()
                .is_some_and(|v| v.starts_with("3.0.") || v.starts_with("3.1.")),
        "unsupported version"
    );
    let mut operations = vec![];
    let mut remaining = 512;
    let mut bytes = 0;
    for (path, item) in doc["paths"].as_object().context("missing paths")? {
        let item = deref(&doc, item)?;
        for method in VERBS {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let responses = operation["responses"]
                .as_object()
                .context("missing responses")?;
            let Some((status, response)) = responses
                .iter()
                .filter_map(|(s, v)| {
                    s.parse::<u16>()
                        .ok()
                        .filter(|n| (200..300).contains(n))
                        .map(|n| (n, v))
                })
                .min_by_key(|x| x.0)
            else {
                continue;
            };
            let response = deref(&doc, response)?;
            let media = &response["content"]["application/json"];
            let example = if status == 204 || status == 205 {
                Value::Null
            } else if swagger {
                if let Some(v) = response["examples"].get("application/json") {
                    v.clone()
                } else {
                    sample(&doc, &response["schema"], 0, &mut remaining)?
                }
            } else if let Some(v) = media.get("example") {
                v.clone()
            } else if let Some(v) = media["examples"]
                .as_object()
                .and_then(|o| o.values().next())
            {
                deref(&doc, v)?
                    .get("value")
                    .context("expected inline example")?
                    .clone()
            } else {
                sample(&doc, &media["schema"], 0, &mut remaining)?
            };
            let input = crate::contract_input::compile_input(
                &doc,
                item,
                operation,
                swagger,
                &mut remaining,
            )?;
            bytes += serde_json::to_vec(&input)?.len();
            bytes += serde_json::to_vec(&example)?.len();
            ensure!(
                bytes <= 256 * 1024 && operations.len() < 64,
                "too many operations or examples"
            );
            operations.push(Operation {
                input,
                path: path.clone(),
                method: method.to_ascii_uppercase(),
                status,
                example,
            });
        }
    }
    ensure!(!operations.is_empty(), "missing supported operations");
    validate(&operations)?;
    Ok(operations)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn swagger_yaml_response_example_and_path_bounds() {
        let ops=compile("swagger: '2.0'\npaths:\n  /jobs/{id}:\n    get:\n      responses:\n        '200':\n          examples:\n            application/json: {state: ready}").unwrap();
        let o = &ops[0];
        assert_eq!(o.example["state"], "ready");
        assert!(o.matches("GET", "/jobs/23"));
        assert!(!o.matches("POST", "/jobs/23"));
        for p in ["/jobs/..", "/jobs/a%2fb", "/jobs/", "/jobs/13/reset"] {
            assert!(!o.matches("GET", p));
        }
    }
    #[test]
    fn local_schema_only() {
        let doc = r##"{"openapi":"3.1.0","paths":{"/detect":{"post":{"responses":{"200":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Item"}}}}}}}},"components":{"schemas":{"Item":{"properties":{"name":{"type":"string"},"count":{"type":"integer"}}}}}}"##;
        assert_eq!(
            compile(doc).unwrap()[0].example,
            json!({"name":"example","count":0})
        );
        assert!(compile(&doc.replace("#/components/schemas/Item", "https://example.org")).is_err());
    }
}
