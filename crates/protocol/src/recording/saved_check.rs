//! A read-only view of either saved recording format.

use super::{
    DecodeError, RECORDING_CHECK_BYTE_LIMIT, RecordingCheck, RecordingCompletion, RecordingOutcome,
    decode::{decode_check_document, read_document},
    operations::{OperationRecordingCheck, OperationRecordingOutcome},
};
use crate::{Instance, WorkUnits};

/// A normalized view for inspecting a saved report. Decoding establishes its
/// structural validity. Checking the original recording or replaying the
/// claimed model path requires the model engine.
#[derive(Debug)]
pub struct SavedRecordingCheck {
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub implementation_revision: String,
    pub mapping_revision: String,
    pub mapping_sha256: String,
    pub recording_sha256: String,
    pub completion: RecordingCompletion,
    pub work: WorkUnits,
    pub uses_operation_mapping: bool,
    pub result: OperationRecordingOutcome,
}

impl SavedRecordingCheck {
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let doc = read_document(bytes, RECORDING_CHECK_BYTE_LIMIT)?;
        if doc["schema"].as_str() == Some("model-workbench/operation-recording-check/v1") {
            OperationRecordingCheck::decode_document(doc).map(Self::from_operation)
        } else {
            decode_check_document(doc).map(Self::from_legacy)
        }
    }

    fn from_operation(report: OperationRecordingCheck) -> Self {
        Self {
            source_sha256: report.source_sha256,
            scenario: report.scenario,
            property: report.property,
            instance: report.instance,
            implementation_revision: report.implementation_revision,
            mapping_revision: report.mapping_revision,
            mapping_sha256: report.mapping_sha256,
            recording_sha256: report.recording_sha256,
            completion: report.completion,
            work: report.work,
            uses_operation_mapping: true,
            result: report.result,
        }
    }

    fn from_legacy(report: RecordingCheck) -> Self {
        use OperationRecordingOutcome as Outcome;

        let result = match report.result {
            RecordingOutcome::Matched { steps, path } => Outcome::Matched {
                path,
                command_ends: (1..=steps).collect(),
            },
            RecordingOutcome::Mismatch {
                step,
                observed,
                expected_examples,
            } => Outcome::Mismatch {
                step,
                observed,
                expected_examples,
            },
            RecordingOutcome::Unresolved { step, reason } => Outcome::Unresolved { step, reason },
        };
        Self {
            source_sha256: report.source_sha256,
            scenario: report.scenario,
            property: report.property,
            instance: report.instance,
            implementation_revision: report.implementation_revision,
            mapping_revision: report.mapping_revision,
            mapping_sha256: report.mapping_sha256,
            recording_sha256: report.recording_sha256,
            completion: report.completion,
            work: report.work,
            uses_operation_mapping: false,
            result,
        }
    }
}
