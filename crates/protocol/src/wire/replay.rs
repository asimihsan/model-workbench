//! Portable operands for replay and its related presentations.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::check::string_enum;
use crate::{WorkUnits, diagram::DiagramDetail, strict_json::Strict};

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum ReplayRequest<'a> {
    Replay(ReplayArguments<'a>),
    ReplayDiagram(ReplayDiagramArguments<'a>),
    ShortenLoop(ShortenLoopArguments<'a>),
}

impl<'de> Deserialize<'de> for ReplayRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(mut request) = Strict::deserialize(d)?;
        let fields = request
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a replay request object"))?;
        let operation = fields.remove("operation");
        match operation.as_ref().and_then(serde_json::Value::as_str) {
            Some("replay") => ReplayArguments::deserialize(&request).map(Self::Replay),
            Some("replay_diagram") => {
                ReplayDiagramArguments::deserialize(&request).map(Self::ReplayDiagram)
            }
            Some("shorten_loop") => {
                ShortenLoopArguments::deserialize(&request).map(Self::ShortenLoop)
            }
            _ => return Err(D::Error::custom("expected a replay operation")),
        }
        .map_err(D::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReplayArguments<'a> {
    pub source: Cow<'a, str>,
    pub trace: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_limit: Option<WorkUnits>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explain_fairness: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard_work_limit: Option<WorkUnits>,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReplayDiagramArguments<'a> {
    pub source: Cow<'a, str>,
    pub trace: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_limit: Option<WorkUnits>,
    #[serde(default, deserialize_with = "string_enum")]
    pub detail: DiagramDetail,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ShortenLoopArguments<'a> {
    pub source: Cow<'a, str>,
    pub trace: Cow<'a, str>,
    pub work_limit: WorkUnits,
}

/// A replay success contains either no fairness explanation, the explicit
/// finite-replay null, or the loop observations and optional guard diagnosis.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(untagged, deny_unknown_fields)]
pub enum ReplayReport {
    Plain {
        #[serde(flatten)]
        witness: ReplayWitness,
        lasso: Option<crate::Lasso>,
    },
    Finite {
        #[serde(flatten)]
        witness: ReplayWitness,
        lasso: (),
        fairness: (),
    },
    Loop {
        #[serde(flatten)]
        witness: ReplayWitness,
        lasso: crate::Lasso,
        fairness: crate::replay_fairness::Explanation,
        disabling_edges: crate::replay_fairness::Disabling,
        #[cfg_attr(
            feature = "report-schema",
            schemars(with = "crate::replay_guards::Guards")
        )]
        #[serde(skip_serializing_if = "Option::is_none")]
        guards: Option<crate::replay_guards::Guards>,
    },
}

impl ReplayReport {
    pub fn requires_presentation(&self) -> bool {
        !matches!(self, Self::Plain { .. })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReplayKind {
    Replay,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReplayWitness {
    pub kind: ReplayKind,
    pub selection: crate::SelectionInfo,
    pub instance: crate::Instance,
    pub trace_sha256: String,
    pub witness: crate::Witness,
    pub work: WorkUnits,
}

pub const REPLAY_DIAGRAM_PRESENTATION: bool = true;
pub const SHORTEN_LOOP_PRESENTATION: bool = true;

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<ReplayRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({
            "replay": ["explain_fairness"],
            "replay_diagram": REPLAY_DIAGRAM_PRESENTATION,
            "shorten_loop": SHORTEN_LOOP_PRESENTATION,
        }),
    );
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn reply_schema() -> schemars::Schema {
    closed_reply_schema::<ReplayReport>(&["SelectionInfo", "Range_of_uint"])
}

#[cfg(feature = "report-schema")]
pub(crate) fn diagram_reply_schema() -> schemars::Schema {
    closed_reply_schema::<crate::diagram::Diagram>(&["SelectionInfo"])
}

#[cfg(feature = "report-schema")]
fn closed_reply_schema<T: schemars::JsonSchema>(records: &[&str]) -> schemars::Schema {
    use crate::{report_schema::for_serialize, wire::WireReply};
    let mut schema = for_serialize::<WireReply<T>>();
    let definitions = schema
        .as_object_mut()
        .expect("wire reply schema is an object")
        .get_mut("$defs")
        .and_then(serde_json::Value::as_object_mut)
        .expect("wire reply has local schema definitions");
    for record in records {
        definitions
            .get_mut(*record)
            .and_then(serde_json::Value::as_object_mut)
            .expect("wire reply contains the fixed record")
            .insert(
                "additionalProperties".into(),
                serde_json::Value::Bool(false),
            );
    }
    schema
}
