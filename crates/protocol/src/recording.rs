//! Typed, versioned recording contracts used by the library and CLI.
mod decode;
pub mod operations;
mod response;
mod saved_check;

pub use decode::{DecodeError, decode_mapping, decode_recording, decode_recording_check};
pub use response::{
    ObservedObligation, RecordingContinuation, RecordingContinuationOutcome, RecordingResponse,
    RecordingResponseKind,
};
pub use saved_check::SavedRecordingCheck;
use serde::{Deserialize, Serialize};

use crate::{Binding, Instance, Value, Witness, WorkUnits};

pub const RECORDING_BYTE_LIMIT: usize = 256 * 1024;
pub const OBSERVATION_MAPPING_BYTE_LIMIT: usize = 64 * 1024;
pub const RECORDING_CHECK_BYTE_LIMIT: usize = 16 * 1024 * 1024;
pub const RECORDING_STEP_LIMIT: usize = 256;
pub const EXPECTED_OBSERVATION_LIMIT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MappingKind {
    Observation,
    Operation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum MappingSchema {
    #[serde(rename = "model-workbench/observation-mapping/v1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum RecordingSchema {
    #[serde(rename = "model-workbench/recording/v1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum RecordingReportSchema {
    #[serde(rename = "model-workbench/recording-check/v1")]
    V1,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ObservationMapping {
    pub schema: MappingSchema,
    pub revision: String,
    pub fields: Vec<ObservationField>,
    pub commands: Vec<CommandMapping>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ObservationField {
    pub field: String,
    pub required: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CommandMapping {
    pub command: String,
    pub parameters: Vec<String>,
    pub alternatives: Vec<ActionMapping>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ActionMapping {
    pub action: String,
    pub when: Vec<Binding>,
    pub arguments: Vec<ArgumentMapping>,
    pub reply: ReplyMapping,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ArgumentMapping {
    pub parameter: String,
    pub input: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReplyMapping {
    Literal {
        value: String,
    },
    Destination {
        field: String,
        cases: Vec<ReplyCase>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReplyCase {
    pub value: Value,
    pub reply: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RecordingCompletion {
    Complete,
    Interrupted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ExternalRecording {
    pub schema: RecordingSchema,
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub implementation_revision: String,
    pub mapping_revision: String,
    pub mapping_sha256: String,
    pub initial: Option<Vec<Binding>>,
    pub steps: Vec<RecordedCommand>,
    pub completion: RecordingCompletion,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RecordedCommand {
    pub command: String,
    pub arguments: Vec<Binding>,
    pub reply: Option<String>,
    pub destination: Option<Vec<Binding>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct RecordingCheck {
    pub schema: RecordingReportSchema,
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub implementation_revision: String,
    pub mapping_revision: String,
    pub mapping_sha256: String,
    pub recording_sha256: String,
    pub completion: RecordingCompletion,
    pub work_limit: WorkUnits,
    pub work: WorkUnits,
    pub result: RecordingOutcome,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RecordingOutcome {
    Matched {
        steps: usize,
        path: Witness,
    },
    Mismatch {
        step: usize,
        observed: ComparedObservation,
        expected_examples: Vec<ObservationCandidate>,
    },
    Unresolved {
        step: usize,
        reason: RecordingStop,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RecordingStop {
    Budget,
    MissingObservation,
    Interrupted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ComparedObservation {
    pub command: Option<String>,
    pub arguments: Vec<Binding>,
    pub reply: Option<String>,
    pub fields: Vec<Binding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ObservationCandidate {
    pub action: Option<String>,
    pub reply: Option<String>,
    pub fields: Vec<Binding>,
}
