//! Retain only enough information for an operator to try an approved route.
use super::contract::{deref, sample};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum Auth {
    Bearer,
    Basic,
    Header { name: String },
    Unsupported,
    Anonymous,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    pub required: bool,
    pub example: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub summary: String,
    pub body: Option<Value>,
    pub query: Vec<Parameter>,
    pub auth: Vec<Auth>,
}

fn allowed_key(s: &str) -> bool {
    let name = s.to_ascii_lowercase();
    name.len() <= 80
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && (name == "api-key"
            || name == "apikey"
            || (name.starts_with("x-")
                && (name.ends_with("key") || name.ends_with("token"))
                && !name.starts_with("x-forwarded")
                && !name.starts_with("x-serveshift")))
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.summary.len() <= 512
                && self.query.len() <= 32
                && self.auth.len() <= 12
                && serde_json::to_vec(self)?.len() <= 32768,
            "operation input too large"
        );
        let mut names = std::collections::BTreeSet::new();
        for q in &self.query {
            ensure!(
                !q.name.is_empty()
                    && q.name.len() <= 128
                    && names.insert(&q.name)
                    && q.name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-._[]".contains(&c))
                    && q.example.len() <= 1024,
                "unsupported query parameter"
            );
        }
        for auth in &self.auth {
            if let Auth::Header { name } = auth {
                ensure!(allowed_key(name), "unsupported API key header")
            }
        }
        Ok(())
    }
}

fn security(doc: &Value, op: &Value, swagger: bool) -> Result<Vec<Auth>> {
    let schemes = if swagger {
        &doc["securityDefinitions"]
    } else {
        &doc["components"]["securitySchemes"]
    };
    let mut choices = vec![];
    let Some(requirements) = op.get("security").or_else(|| doc.get("security")) else {
        return Ok(choices);
    };
    for group in requirements
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("invalid security options"))?
    {
        let map = group
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("invalid security requirement"))?;
        if map.is_empty() {
            choices.push(Auth::Anonymous);
            continue;
        }
        if map.len() != 1 {
            choices.push(Auth::Unsupported);
            continue;
        }
        let key = map.keys().next().unwrap();
        let scheme = deref(doc, &schemes[key])?;
        let kind = scheme["type"].as_str().unwrap_or("");
        let http = scheme["scheme"].as_str().unwrap_or("").to_ascii_lowercase();
        let name = scheme["name"].as_str().unwrap_or("");
        choices.push(match (kind, http.as_str()) {
            ("http", "bearer") => Auth::Bearer,
            ("http", "basic") | ("basic", _) => Auth::Basic,
            ("apiKey", _) if scheme["in"] == "header" && allowed_key(name) => Auth::Header {
                name: name.to_string(),
            },
            _ => Auth::Unsupported,
        });
    }
    Ok(choices)
}

pub fn compile_input(
    doc: &Value,
    item: &Value,
    op: &Value,
    swagger: bool,
    remaining: &mut usize,
) -> Result<Input> {
    let mut input = Input {
        summary: op["summary"].as_str().unwrap_or("").to_owned(),
        auth: security(doc, op, swagger)?,
        ..Input::default()
    };
    let mut query = BTreeMap::new();
    for level in [item, op] {
        for param in level["parameters"].as_array().into_iter().flatten() {
            let p = deref(doc, param)?;
            if swagger && p["in"] == "body" {
                input.body = Some(sample(doc, &p["schema"], 0, remaining)?);
            }
            if p["in"] != "query" {
                continue;
            }
            let name = p["name"].as_str().unwrap_or("").to_owned();
            let example = p
                .get("example")
                .or_else(|| p.get("default"))
                .or_else(|| p["schema"].get("default"))
                .or_else(|| p["schema"].get("example"))
                .filter(|v| v.is_string() || v.is_number() || v.is_boolean())
                .map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| v.to_string())
                })
                .unwrap_or_default();
            query.insert(
                name.clone(),
                Parameter {
                    name,
                    example,
                    required: p["required"] == true,
                },
            );
        }
    }
    input.query = query.into_values().collect();
    if let Some(body) = op.get("requestBody") {
        let json = &deref(doc, body)?["content"]["application/json"];
        if !json.is_null() {
            input.body = Some(if let Some(example) = json.get("example") {
                example.clone()
            } else if let Some(named) = json["examples"].as_object().and_then(|o| o.values().next())
            {
                deref(doc, named)?["value"].clone()
            } else {
                sample(doc, &json["schema"], 0, remaining)?
            });
        }
    }
    input.validate()?;
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::compile;

    #[test]
    fn swagger_globals_and_public_override() {
        let input = r#"{
          "swagger":"2.0",
          "securityDefinitions":{"auth":{"type":"apiKey","in":"header","name":"X-API-Key"}},
          "security":[{"auth":[]}],
          "paths":{"/items":{
            "post":{"parameters":[{"name":"data","in":"body","schema":{"example":{"count":5}}}],
              "responses":{"200":{"description":"ok"}}},
            "get":{"security":[],"responses":{"200":{"description":"ok"}}}
          }}
        }"#;
        let operations = compile(input).unwrap();
        assert!(operations[0].input.auth.is_empty());
        assert_eq!(operations[1].input.body.as_ref().unwrap()["count"], 5);
        assert_eq!(
            operations[1].input.auth,
            vec![Auth::Header {
                name: "X-API-Key".into()
            }]
        );
        for header in [
            "Host",
            "Cookie",
            "X-Forwarded-Key",
            "Content-Length",
            "X-ServeShift-Key",
        ] {
            let edited = input.replace("X-API-Key", header);
            assert_eq!(
                compile(&edited).unwrap()[1].input.auth,
                vec![Auth::Unsupported]
            );
        }
    }
}
