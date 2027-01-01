//! Finite obligations found along one independently replayed modeled path.

use serde::{Deserialize, Serialize};

use crate::{Binding, WorkUnits};

/// Indices count states, with the initial valuation at zero. Equal indices
/// record an immediate response. An outstanding obligation has no response.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ObservedObligation {
    pub triggered_at: usize,
    pub responded_at: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RecordingResponseKind {
    RecordingResponse,
    RecordingContinuation,
}

/// A worker response about the supplied modeled path. The digest identifies
/// the exact supplied check report. This response does not certify the mapping.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RecordingResponse {
    pub kind: RecordingResponseKind,
    pub source_sha256: String,
    pub scenario: String,
    pub path_property: String,
    pub recording_report_sha256: String,
    pub property: String,
    pub grounding: Option<Vec<Binding>>,
    pub obligations: Vec<ObservedObligation>,
    pub observed_states: usize,
    pub cutoff: bool,
    pub setup_work: WorkUnits,
    pub replay_work: WorkUnits,
    pub observation_work: WorkUnits,
}

/// Fair futures from the end of one replayed model path.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RecordingContinuation {
    pub kind: RecordingResponseKind,
    pub source_sha256: String,
    pub scenario: String,
    pub path_property: String,
    pub recording_report_sha256: String,
    pub property: String,
    pub grounding: Vec<Binding>,
    pub trigger: usize,
    pub outcome: RecordingContinuationOutcome,
    pub setup_work: WorkUnits,
    pub continuation_work: WorkUnits,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecordingContinuationOutcome {
    NotYetTriggered,
    Discharged,
    NoFairFailure,
    FairFailure { trace: String },
    Cutoff,
}
