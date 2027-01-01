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

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    crate::report_schema::for_deserialize::<ReplayRequest<'static>>()
}
