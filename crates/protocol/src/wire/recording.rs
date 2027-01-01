//! Wire inputs for checking a recording and observing a modeled response.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{
    Binding, WorkUnits,
    recording::MappingKind,
    strict_json::{Strict, binding_shapes},
};

use super::check::string_enum;

mod reply;
pub use reply::*;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum RecordingRequest<'a> {
    CheckRecording(CheckRecordingArguments<'a>),
    RecordingResponse(RecordingResponseArguments<'a>),
    RecordingContinuation(RecordingContinuationArguments<'a>),
}

impl<'de> Deserialize<'de> for RecordingRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(mut input) = Strict::deserialize(d)?;
        let fields = input
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a recording request object"))?;
        let operation = fields.remove("operation");
        match operation.as_ref().and_then(serde_json::Value::as_str) {
            Some("check_recording") => {
                CheckRecordingArguments::deserialize(&input).map(Self::CheckRecording)
            }
            Some("recording_response") => {
                RecordingResponseArguments::deserialize(&input).map(Self::RecordingResponse)
            }
            Some("recording_continuation") => {
                RecordingContinuationArguments::deserialize(&input).map(Self::RecordingContinuation)
            }
            _ => return Err(D::Error::custom("expected a recording operation")),
        }
        .map_err(D::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CheckRecordingArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    #[serde(deserialize_with = "string_enum")]
    pub mapping_kind: MappingKind,
    pub mapping: Cow<'a, str>,
    pub recording: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_limit: Option<WorkUnits>,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RecordingResponseArguments<'a> {
    pub source: Cow<'a, str>,
    pub recording_report: Cow<'a, str>,
    pub property: Cow<'a, str>,
    #[serde(deserialize_with = "grounded_bindings")]
    pub grounding: Vec<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_limit: Option<WorkUnits>,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RecordingContinuationArguments<'a> {
    #[serde(flatten)]
    pub response: RecordingResponseArguments<'a>,
    pub trigger: u32,
}

fn grounded_bindings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Binding>, D::Error> {
    let Strict(grounding) = Strict::deserialize(d)?;
    decode_grounding(&grounding).map_err(D::Error::custom)
}

pub(crate) fn decode_grounding(
    grounding: &serde_json::Value,
) -> Result<Vec<Binding>, serde_json::Error> {
    if !binding_shapes(grounding) {
        return Err(serde_json::Error::custom(
            "response grounding requires an array of typed bindings",
        ));
    }
    Vec::deserialize(grounding)
}
