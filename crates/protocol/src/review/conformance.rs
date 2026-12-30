//! Review inventory with independently reproducible implementation evidence.
use serde::{Deserialize, Serialize, de::Error as _};
use serde_json::Error;

use super::{Entry, Header, decode_inventory, valid_digest, validate_entries};
use crate::{
    Instance, WorkUnits,
    recording::{RECORDING_STEP_LIMIT, RecordingCompletion, RecordingStop},
};

pub const MAX_RECORDINGS: usize = 8;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum ConformanceSchema {
    #[serde(rename = "model-workbench/review-inventory/v2")]
    V2,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ConformanceInventory<'a> {
    pub header: Header<'a, ConformanceSchema>,
    pub entries: Vec<Entry<'a>>,
    pub recordings: Vec<RecordingEvidence>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MappingKind {
    Observation,
    Operation,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RecordingEvidence {
    pub id: usize,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub implementation_revision: String,
    pub mapping_revision: String,
    pub mapping_kind: MappingKind,
    pub mapping_sha256: String,
    pub recording_sha256: String,
    /// Digest of the reproduced `check-recording --json` output, including its newline.
    pub report_sha256: String,
    pub completion: RecordingCompletion,
    pub work: WorkUnits,
    pub outcome: ConformanceOutcome,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConformanceOutcome {
    Matched { commands: usize },
    Mismatch { step: usize },
    Unresolved { step: usize, reason: RecordingStop },
}

impl ConformanceInventory<'static> {
    /// Decode bounded, structurally consistent evidence. Reproduce the checks
    /// using the original model, mappings, and recordings to establish trust.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let inventory: Self = decode_inventory(bytes)?;
        if inventory.recordings.is_empty() {
            return Err(Error::custom(
                "invalid review conformance inventory version or size",
            ));
        }
        validate_entries(&inventory.header, &inventory.entries)?;
        validate_recordings(
            &inventory.header,
            inventory.entries.len(),
            &inventory.recordings,
        )?;
        Ok(inventory)
    }
}

pub(super) fn validate_recordings<V>(
    header: &Header<'_, V>,
    entries: usize,
    recordings: &[RecordingEvidence],
) -> Result<(), Error> {
    if recordings.len() > MAX_RECORDINGS {
        return Err(Error::custom("too many review recordings"));
    }
    for (index, receipt) in recordings.iter().enumerate() {
        if receipt.id != entries + index + 1
            || receipt.scenario.is_empty()
            || receipt.property.is_empty()
            || receipt.implementation_revision.is_empty()
            || receipt.mapping_revision.is_empty()
            || !valid_digest(&receipt.mapping_sha256)
            || !valid_digest(&receipt.recording_sha256)
            || !valid_digest(&receipt.report_sha256)
            || receipt.work.0 > header.work_limit_per_phase.0
            || !receipt.valid_position()
        {
            return Err(Error::custom(
                "invalid review recording evidence identity or outcome",
            ));
        }
    }
    Ok(())
}

impl RecordingEvidence {
    fn valid_position(&self) -> bool {
        match self.outcome {
            ConformanceOutcome::Matched { commands } => {
                self.completion == RecordingCompletion::Complete && commands <= RECORDING_STEP_LIMIT
            }
            ConformanceOutcome::Unresolved {
                step,
                reason: RecordingStop::Interrupted,
            } => {
                self.completion == RecordingCompletion::Interrupted
                    && (1..=RECORDING_STEP_LIMIT + 1).contains(&step)
            }
            ConformanceOutcome::Mismatch { step } | ConformanceOutcome::Unresolved { step, .. } => {
                step <= RECORDING_STEP_LIMIT
            }
        }
    }
}
