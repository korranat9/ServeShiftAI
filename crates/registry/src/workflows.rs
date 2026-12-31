//! Operator-reviewed ComfyUI workflow templates and closed-world input bounds.
//! No client may supply arbitrary graph nodes, model paths or filesystem prefixes.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const MAX_SAFE_INT: i64 = 9_007_199_254_740_991;
const MAX_INPUTS: usize = 32;
const MAX_LINKS: usize = 16;
const MAX_NODES: usize = 256;
const MAX_ERROR_NODES: usize = 32;

pub type Workflows = BTreeMap<String, Workflow>;

fn default_max_mib() -> u32 {
    32
}
fn default_max_len() -> usize {
    2000
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormat {
    Mp4,
    Png,
    Webp,
    Jpeg,
}

impl OutputFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Jpeg => "jpg",
        }
    }
    pub fn mime(self) -> &'static str {
        match self {
            Self::Mp4 => "video/mp4",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
            Self::Jpeg => "image/jpeg",
        }
    }
    pub fn matches_filename(self, name: &str) -> bool {
        if name.is_empty()
            || name.len() > 256
            || name.contains(['/', '\\', '\0'])
            || name == "."
            || name == ".."
            || name.chars().any(char::is_control)
        {
            return false;
        }
        let lower = name.to_ascii_lowercase();
        match self {
            Self::Mp4 => lower.ends_with(".mp4"),
            Self::Png => lower.ends_with(".png"),
            Self::Webp => lower.ends_with(".webp"),
            Self::Jpeg => lower.ends_with(".jpg") || lower.ends_with(".jpeg"),
        }
    }
    pub fn matches_magic(self, data: &[u8]) -> bool {
        match self {
            Self::Mp4 => data.get(4..8) == Some(b"ftyp"),
            Self::Png => data.starts_with(b"\x89PNG\r\n\x1a\n"),
            Self::Webp => data.get(0..4) == Some(b"RIFF") && data.get(8..12) == Some(b"WEBP"),
            Self::Jpeg => data.starts_with(&[0xff, 0xd8, 0xff]),
        }
    }
}

pub fn ext_for_mime(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/jpeg" => "jpg",
        _ => "mp4",
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OutputSpec {
    pub node: String,
    #[serde(default)]
    pub subfolder: String,
    pub format: OutputFormat,
    #[serde(default = "default_max_mib")]
    pub max_mib: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum InputKind {
    String {
        #[serde(default = "default_max_len")]
        max_len: usize,
        #[serde(default)]
        non_empty: bool,
        #[serde(default)]
        choices: Vec<String>,
    },
    Integer {
        min: i64,
        max: i64,
        #[serde(default)]
        step: Option<u64>,
        #[serde(default)]
        choices: Vec<i64>,
    },
    Number {
        min: f64,
        max: f64,
    },
    Boolean,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WorkflowInput {
    pub node: String,
    pub field: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(flatten)]
    pub kind: InputKind,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkflowLink {
    Equal {
        from_node: String,
        from_field: String,
        to_node: String,
        to_field: String,
    },
    Map {
        from_node: String,
        from_field: String,
        to_node: String,
        to_field: String,
        pairs: Vec<(Value, Value)>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    pub name: String,
    pub graph: Value,
    pub output: OutputSpec,
    #[serde(default)]
    pub inputs: Vec<WorkflowInput>,
    #[serde(default)]
    pub links: Vec<WorkflowLink>,
    #[serde(default)]
    pub error_nodes: BTreeMap<String, String>,
}

fn safe_subfolder(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    path.len() <= 128
        && path.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
}

fn safe_error_code(code: &str) -> bool {
    (1..=48).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn node_field<'a>(graph: &'a Value, node: &str, field: &str) -> Option<&'a Value> {
    graph
        .as_object()?
        .get(node)?
        .get("inputs")?
        .as_object()?
        .get(field)
}

impl InputKind {
    fn validate_rule(&self) -> Result<()> {
        match self {
            Self::String {
                max_len, choices, ..
            } => {
                ensure!((1..=8192).contains(max_len), "invalid string max_len");
                ensure!(choices.len() <= 64, "too many string choices");
                for c in choices {
                    ensure!(
                        c.chars().count() <= *max_len && !c.contains('\0'),
                        "invalid string choice"
                    );
                }
            }
            Self::Integer {
                min,
                max,
                step,
                choices,
            } => {
                ensure!(
                    *min <= *max && *min >= -MAX_SAFE_INT && *max <= MAX_SAFE_INT,
                    "invalid integer bounds"
                );
                if let Some(s) = step {
                    ensure!(*s > 0, "integer step must be positive");
                }
                ensure!(choices.len() <= 64, "too many integer choices");
                for c in choices {
                    ensure!(self.check(&json!(c)), "integer choice out of bounds");
                }
            }
            Self::Number { min, max } => {
                ensure!(
                    min.is_finite() && max.is_finite() && min <= max,
                    "invalid numeric bounds"
                );
            }
            Self::Boolean => {}
        }
        Ok(())
    }

    fn check(&self, value: &Value) -> bool {
        match self {
            Self::String {
                max_len,
                non_empty,
                choices,
            } => value.as_str().is_some_and(|s| {
                !s.contains('\0')
                    && s.chars().count() <= *max_len
                    && (!*non_empty || !s.trim().is_empty())
                    && (choices.is_empty() || choices.iter().any(|c| c == s))
            }),
            Self::Integer {
                min,
                max,
                step,
                choices,
            } => value.as_i64().is_some_and(|n| {
                n >= *min
                    && n <= *max
                    && step.is_none_or(|s| n.abs_diff(*min).is_multiple_of(s))
                    && (choices.is_empty() || choices.contains(&n))
            }),
            Self::Number { min, max } => value
                .as_f64()
                .is_some_and(|n| n.is_finite() && n >= *min && n <= *max),
            Self::Boolean => value.is_boolean(),
        }
    }
}

impl Workflow {
    pub fn builtin_wan(graph: Value) -> Self {
        Self {
            name: "Wan 2.2 · Thai narration".into(),
            graph,
            output: OutputSpec {
                node: "12".into(),
                subfolder: "ServeShiftAI".into(),
                format: OutputFormat::Mp4,
                max_mib: 32,
            },
            inputs: vec![
                WorkflowInput {
                    node: "4".into(),
                    field: "text".into(),
                    label: Some("Scene description".into()),
                    kind: InputKind::String {
                        max_len: 2000,
                        non_empty: true,
                        choices: vec![],
                    },
                },
                WorkflowInput {
                    node: "5".into(),
                    field: "text".into(),
                    label: Some("Negative prompt".into()),
                    kind: InputKind::String {
                        max_len: 1000,
                        non_empty: false,
                        choices: vec![],
                    },
                },
                WorkflowInput {
                    node: "6".into(),
                    field: "width".into(),
                    label: Some("Width".into()),
                    kind: InputKind::Integer {
                        min: 416,
                        max: 768,
                        step: None,
                        choices: vec![416, 640, 768],
                    },
                },
                WorkflowInput {
                    node: "6".into(),
                    field: "height".into(),
                    label: Some("Height".into()),
                    kind: InputKind::Integer {
                        min: 256,
                        max: 448,
                        step: None,
                        choices: vec![256, 352, 448],
                    },
                },
                WorkflowInput {
                    node: "6".into(),
                    field: "length".into(),
                    label: Some("Frames".into()),
                    kind: InputKind::Integer {
                        min: 17,
                        max: 121,
                        step: Some(4),
                        choices: vec![],
                    },
                },
                WorkflowInput {
                    node: "8".into(),
                    field: "steps".into(),
                    label: Some("Steps".into()),
                    kind: InputKind::Integer {
                        min: 4,
                        max: 40,
                        step: None,
                        choices: vec![],
                    },
                },
                WorkflowInput {
                    node: "8".into(),
                    field: "seed".into(),
                    label: Some("Seed".into()),
                    kind: InputKind::Integer {
                        min: 0,
                        max: MAX_SAFE_INT,
                        step: None,
                        choices: vec![],
                    },
                },
                WorkflowInput {
                    node: "10".into(),
                    field: "text".into(),
                    label: Some("Thai narration".into()),
                    kind: InputKind::String {
                        max_len: 120,
                        non_empty: false,
                        choices: vec![],
                    },
                },
                WorkflowInput {
                    node: "10".into(),
                    field: "voice".into(),
                    label: Some("Voice".into()),
                    kind: InputKind::String {
                        max_len: 16,
                        non_empty: true,
                        choices: vec!["female".into(), "male".into()],
                    },
                },
                WorkflowInput {
                    node: "10".into(),
                    field: "frames".into(),
                    label: Some("Narration frames".into()),
                    kind: InputKind::Integer {
                        min: 17,
                        max: 121,
                        step: Some(4),
                        choices: vec![],
                    },
                },
            ],
            links: vec![
                WorkflowLink::Map {
                    from_node: "6".into(),
                    from_field: "width".into(),
                    to_node: "6".into(),
                    to_field: "height".into(),
                    pairs: vec![
                        (json!(416), json!(256)),
                        (json!(640), json!(352)),
                        (json!(768), json!(448)),
                    ],
                },
                WorkflowLink::Equal {
                    from_node: "6".into(),
                    from_field: "length".into(),
                    to_node: "10".into(),
                    to_field: "frames".into(),
                },
            ],
            error_nodes: BTreeMap::from([("ServeShiftNarration".into(), "narration_error".into())]),
        }
    }

    pub fn validate_spec(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 96
                && !self.name.chars().any(char::is_control),
            "invalid workflow name"
        );
        let nodes = self
            .graph
            .as_object()
            .context("workflow graph must be an object")?;
        ensure!(
            !nodes.is_empty() && nodes.len() <= MAX_NODES,
            "invalid workflow node count"
        );
        for (id, node) in nodes {
            ensure!(
                super::token(id) && id.len() <= 48,
                "invalid workflow node id"
            );
            let obj = node
                .as_object()
                .context("workflow node must be an object")?;
            ensure!(
                obj.get("class_type")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty() && s.len() <= 128 && !s.contains('\0')),
                "workflow node missing class_type"
            );
            ensure!(
                obj.get("inputs").is_some_and(Value::is_object),
                "workflow node missing inputs object"
            );
        }
        ensure!(
            nodes.contains_key(&self.output.node),
            "workflow output node missing from graph"
        );
        ensure!(
            safe_subfolder(&self.output.subfolder),
            "invalid workflow output subfolder"
        );
        ensure!(
            (1..=128).contains(&self.output.max_mib),
            "workflow max_mib must be between 1 and 128"
        );
        ensure!(self.inputs.len() <= MAX_INPUTS, "too many workflow inputs");
        let mut seen = BTreeSet::new();
        for input in &self.inputs {
            ensure!(
                seen.insert((input.node.as_str(), input.field.as_str())),
                "duplicate workflow input"
            );
            if let Some(label) = &input.label {
                ensure!(
                    !label.trim().is_empty()
                        && label.len() <= 64
                        && !label.chars().any(char::is_control),
                    "invalid workflow input label"
                );
            }
            ensure!(
                node_field(&self.graph, &input.node, &input.field).is_some(),
                "workflow input target missing from graph"
            );
            input.kind.validate_rule()?;
        }
        ensure!(self.links.len() <= MAX_LINKS, "too many workflow links");
        for link in &self.links {
            match link {
                WorkflowLink::Equal {
                    from_node,
                    from_field,
                    to_node,
                    to_field,
                } => {
                    ensure!(
                        node_field(&self.graph, from_node, from_field).is_some()
                            && node_field(&self.graph, to_node, to_field).is_some(),
                        "workflow link target missing from graph"
                    );
                }
                WorkflowLink::Map {
                    from_node,
                    from_field,
                    to_node,
                    to_field,
                    pairs,
                } => {
                    ensure!(
                        !pairs.is_empty() && pairs.len() <= 64,
                        "workflow map link requires 1..=64 pairs"
                    );
                    ensure!(
                        node_field(&self.graph, from_node, from_field).is_some()
                            && node_field(&self.graph, to_node, to_field).is_some(),
                        "workflow link target missing from graph"
                    );
                }
            }
        }
        ensure!(
            self.error_nodes.len() <= MAX_ERROR_NODES,
            "too many workflow error nodes"
        );
        for (node_type, code) in &self.error_nodes {
            ensure!(
                !node_type.trim().is_empty()
                    && node_type.len() <= 128
                    && !node_type.contains('\0')
                    && safe_error_code(code),
                "invalid workflow error node mapping"
            );
        }
        ensure!(
            self.validate_graph(&self.graph),
            "workflow default graph violates its own input rules"
        );
        Ok(())
    }

    pub fn validate_graph(&self, candidate: &Value) -> bool {
        if !candidate.is_object() {
            return false;
        }
        let mut expected = self.graph.clone();
        for input in &self.inputs {
            let Some(value) = node_field(candidate, &input.node, &input.field) else {
                return false;
            };
            if !input.kind.check(value) {
                return false;
            }
            expected[&input.node]["inputs"][&input.field] = value.clone();
        }
        if expected != *candidate {
            return false;
        }
        for link in &self.links {
            match link {
                WorkflowLink::Equal {
                    from_node,
                    from_field,
                    to_node,
                    to_field,
                } => {
                    if node_field(candidate, from_node, from_field)
                        != node_field(candidate, to_node, to_field)
                    {
                        return false;
                    }
                }
                WorkflowLink::Map {
                    from_node,
                    from_field,
                    to_node,
                    to_field,
                    pairs,
                } => {
                    let Some(from) = node_field(candidate, from_node, from_field) else {
                        return false;
                    };
                    let Some(to) = node_field(candidate, to_node, to_field) else {
                        return false;
                    };
                    if !pairs.iter().any(|(k, v)| k == from && v == to) {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn max_bytes(&self) -> usize {
        usize::try_from(self.output.max_mib)
            .unwrap_or(32)
            .saturating_mul(1024 * 1024)
    }

    pub fn summary(&self) -> Value {
        json!({
            "name": self.name,
            "output_node": self.output.node,
            "format": self.output.format,
            "content_type": self.output.format.mime(),
            "max_mib": self.output.max_mib,
            "inputs": self.inputs,
            "links": self.links,
        })
    }
}

pub fn validate_all(workflows: &Workflows) -> Result<()> {
    ensure!(workflows.len() <= super::MAX_SERVICES, "too many workflows");
    for (id, wf) in workflows {
        ensure!(
            super::token(id) && id.len() <= 48 && !id.contains(['/', ':', '.']),
            "invalid workflow service id"
        );
        wf.validate_spec()
            .with_context(|| format!("invalid workflow for service {id}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_png_workflow() -> Workflow {
        Workflow {
            name: "Keyframe PNG".into(),
            graph: json!({
                "1": {"class_type": "CLIPTextEncode", "inputs": {"text": "a quiet harbor"}},
                "2": {"class_type": "KSampler", "inputs": {"steps": 10, "cfg": 4.5, "seed": 1}},
                "3": {"class_type": "SaveImage", "inputs": {"images": ["2", 0], "filename_prefix": "ServeShiftAI/frame"}}
            }),
            output: OutputSpec {
                node: "3".into(),
                subfolder: "ServeShiftAI".into(),
                format: OutputFormat::Png,
                max_mib: 16,
            },
            inputs: vec![
                WorkflowInput {
                    node: "1".into(),
                    field: "text".into(),
                    label: Some("Prompt".into()),
                    kind: InputKind::String {
                        max_len: 500,
                        non_empty: true,
                        choices: vec![],
                    },
                },
                WorkflowInput {
                    node: "2".into(),
                    field: "steps".into(),
                    label: None,
                    kind: InputKind::Integer {
                        min: 4,
                        max: 30,
                        step: None,
                        choices: vec![],
                    },
                },
                WorkflowInput {
                    node: "2".into(),
                    field: "cfg".into(),
                    label: None,
                    kind: InputKind::Number {
                        min: 1.0,
                        max: 12.0,
                    },
                },
                WorkflowInput {
                    node: "2".into(),
                    field: "seed".into(),
                    label: None,
                    kind: InputKind::Integer {
                        min: 0,
                        max: MAX_SAFE_INT,
                        step: None,
                        choices: vec![],
                    },
                },
            ],
            links: vec![],
            error_nodes: BTreeMap::new(),
        }
    }

    #[test]
    fn custom_workflow_validates_closed_graph_and_magic() {
        let wf = sample_png_workflow();
        wf.validate_spec().unwrap();
        let mut ok = wf.graph.clone();
        ok["1"]["inputs"]["text"] = json!("a red bicycle");
        ok["2"]["inputs"]["steps"] = json!(18);
        assert!(wf.validate_graph(&ok));

        let mut bad_prefix = ok.clone();
        bad_prefix["3"]["inputs"]["filename_prefix"] = json!("../escape");
        assert!(!wf.validate_graph(&bad_prefix));

        let mut bad_steps = ok.clone();
        bad_steps["2"]["inputs"]["steps"] = json!(31);
        assert!(!wf.validate_graph(&bad_steps));

        let mut extra_node = ok;
        extra_node["99"] = json!({"class_type": "Shell", "inputs": {}});
        assert!(!wf.validate_graph(&extra_node));

        assert!(OutputFormat::Png.matches_magic(b"\x89PNG\r\n\x1a\nrest"));
        assert!(!OutputFormat::Png.matches_magic(b"testftypmp4"));
        assert!(OutputFormat::Mp4.matches_magic(b"0000ftypisom"));
        assert!(OutputFormat::Webp.matches_magic(b"RIFF1234WEBP"));
        assert!(OutputFormat::Jpeg.matches_magic(&[0xff, 0xd8, 0xff, 0xe0]));
        assert!(!OutputFormat::Png.matches_filename("../a.png"));
        assert!(OutputFormat::Jpeg.matches_filename("frame_01.jpeg"));
    }

    #[test]
    fn invalid_workflow_spec_is_rejected() {
        let mut wf = sample_png_workflow();
        wf.output.subfolder = "../etc".into();
        assert!(wf.validate_spec().is_err());

        let mut wf = sample_png_workflow();
        wf.graph["2"]["inputs"]["steps"] = json!(99);
        assert!(wf.validate_spec().is_err());
    }

    #[test]
    fn json_roundtrip_and_unknown_input_field_rejected() {
        let raw = serde_json::to_string(&sample_png_workflow()).unwrap();
        let parsed: Workflow = serde_json::from_str(&raw).unwrap();
        parsed.validate_spec().unwrap();
        assert_eq!(parsed, sample_png_workflow());

        let mut bad: Value = serde_json::from_str(&raw).unwrap();
        bad["inputs"][0]["extra_key"] = json!(true);
        assert!(serde_json::from_value::<Workflow>(bad).is_err());
    }
}
