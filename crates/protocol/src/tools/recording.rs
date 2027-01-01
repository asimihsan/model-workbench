//! Public recording tool operands, including exact artifact text and grounding.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{QueryName, Text, WorkAllowance, compact_spelling},
};
use crate::{
    Binding,
    recording::{
        MappingKind, OBSERVATION_MAPPING_BYTE_LIMIT, RECORDING_BYTE_LIMIT,
        RECORDING_CHECK_BYTE_LIMIT, RECORDING_STEP_LIMIT,
    },
    strict_json::Strict,
    wire::{
        check::string_enum,
        recording::{
            CheckRecordingArguments, RecordingContinuationArguments, RecordingRequest,
            RecordingResponseArguments, decode_grounding,
        },
    },
};

type MappingText = Text<OBSERVATION_MAPPING_BYTE_LIMIT>;
type RecordingText = Text<RECORDING_BYTE_LIMIT>;
type ReportText = Text<RECORDING_CHECK_BYTE_LIMIT>;
type GroundingText = Text<65_536>;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct CheckRecordingToolArguments(Check);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Check {
    source: ModelSource,
    scenario: QueryName,
    work_limit: WorkAllowance,
    #[cfg_attr(feature = "report-schema", schemars(schema_with = "mapping_schema"))]
    #[serde(deserialize_with = "string_enum")]
    mapping_kind: MappingKind,
    /// Exact observation or operation mapping JSON text. Preserve the original bytes.
    mapping: MappingText,
    /// Exact normalized recording JSON text including its configuration and property.
    recording: RecordingText,
}

impl<'de> Deserialize<'de> for CheckRecordingToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl CheckRecordingToolArguments {
    pub fn engine_request(&self) -> RecordingRequest<'_> {
        let input = &self.0;
        RecordingRequest::CheckRecording(CheckRecordingArguments {
            source: input.source.as_str().into(),
            scenario: input.scenario.as_str().into(),
            work_limit: Some(input.work_limit.units()),
            mapping_kind: input.mapping_kind,
            mapping: input.mapping.as_str().into(),
            recording: input.recording.as_str().into(),
        })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct RecordingResponseToolArguments(Response);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Response {
    source: ModelSource,
    property: QueryName,
    work_limit: WorkAllowance,
    /// Exact JSON text of a complete, matched Workbench recording check, up to 16 MiB.
    recording_report: ReportText,
    /// Compact JSON.stringify of typed response bindings, or [] for an unquantified response.
    #[cfg_attr(feature = "report-schema", schemars(schema_with = "grounding_schema"))]
    grounding: Grounding,
}

impl Response {
    fn request(&self) -> RecordingResponseArguments<'_> {
        RecordingResponseArguments {
            source: self.source.as_str().into(),
            property: self.property.as_str().into(),
            work_limit: Some(self.work_limit.units()),
            recording_report: self.recording_report.as_str().into(),
            grounding: self.grounding.bindings.clone(),
        }
    }
}

impl<'de> Deserialize<'de> for RecordingResponseToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl RecordingResponseToolArguments {
    pub fn engine_request(&self) -> RecordingRequest<'_> {
        RecordingRequest::RecordingResponse(self.0.request())
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct RecordingContinuationToolArguments(Continuation);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Continuation {
    #[serde(flatten)]
    response: Response,
    /// State index from triggered_at in recording_response.
    #[cfg_attr(feature = "report-schema", schemars(range(max = RECORDING_STEP_LIMIT)))]
    #[serde(deserialize_with = "trigger")]
    trigger: u32,
}

impl<'de> Deserialize<'de> for RecordingContinuationToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl RecordingContinuationToolArguments {
    pub fn engine_request(&self) -> RecordingRequest<'_> {
        RecordingRequest::RecordingContinuation(RecordingContinuationArguments {
            response: self.0.response.request(),
            trigger: self.0.trigger,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(transparent)]
struct Grounding {
    original: GroundingText,
    #[serde(skip)]
    bindings: Vec<Binding>,
}

impl<'de> Deserialize<'de> for Grounding {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let original = GroundingText::deserialize(d)?;
        let text = original.as_str();
        let Strict(raw) = serde_json::from_str(text).map_err(D::Error::custom)?;
        let bindings = decode_grounding(&raw).map_err(D::Error::custom)?;
        if !compact_spelling(text) {
            return Err(D::Error::custom(
                "expected compact JSON.stringify text for grounding",
            ));
        }
        Ok(Self { original, bindings })
    }
}

fn trigger<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let trigger = u32::deserialize(d)?;
    if trigger as usize > RECORDING_STEP_LIMIT {
        return Err(D::Error::custom(format_args!(
            "recording trigger exceeds {RECORDING_STEP_LIMIT}"
        )));
    }
    Ok(trigger)
}

fn record<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    let Strict(raw) = Strict::deserialize(d)?;
    if !raw.is_object() {
        return Err(D::Error::custom(
            "expected a recording tool argument record",
        ));
    }
    T::deserialize(&raw).map_err(D::Error::custom)
}

#[cfg(feature = "report-schema")]
fn mapping_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    <MappingKind as schemars::JsonSchema>::json_schema(generator)
}

#[cfg(feature = "report-schema")]
fn grounding_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    use schemars::JsonSchema;
    let mut schema = GroundingText::json_schema(generator);
    schema.insert("minLength".into(), 2.into());
    schema
}
