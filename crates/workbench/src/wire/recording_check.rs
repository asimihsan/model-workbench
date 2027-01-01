//! Check original observation bytes using the same bounded engines as the CLI.
use crate::{Diagnostic, DiagnosticKind, Document};
use model_workbench_protocol::recording::{
    MappingKind, RECORDING_CHECK_BYTE_LIMIT, SavedRecordingCheck,
};
use model_workbench_protocol::wire::recording::CheckedRecording;
use serde::Serialize;
use serde_json::Value as Json;

/// Canonical JSON for a bounded check accepted by the saved-report reader.
#[derive(Serialize)]
#[serde(transparent)]
pub(super) struct ValidatedRecordingCheck(Json);

pub(super) fn execute(
    document: &Document,
    scenario: &str,
    kind: MappingKind,
    mapping: &str,
    recording: &str,
    work_limit: u64,
) -> Result<ValidatedRecordingCheck, Diagnostic> {
    let mapping = mapping.as_bytes();
    let recording = recording.as_bytes();
    let mut output = super::Capped::<RECORDING_CHECK_BYTE_LIMIT>(Vec::new());
    let report = match kind {
        MappingKind::Observation => CheckedRecording::Observation(crate::check_recording(
            document, scenario, mapping, recording, work_limit,
        )?),
        MappingKind::Operation => CheckedRecording::Operation(crate::check_operation_recording(
            document, scenario, mapping, recording, work_limit,
        )?),
    };
    serde_json::to_writer(&mut output, &report).map_err(|_| {
        Diagnostic::new(
            DiagnosticKind::Cutoff,
            "recording report exceeds size limit",
        )
    })?;
    drop(report);
    let bytes = output.0;
    // Every returned check must also be consumable as saved evidence.
    SavedRecordingCheck::decode(&bytes).map_err(|error| super::bad(error.to_string()))?;
    serde_json::from_slice(&bytes)
        .map(ValidatedRecordingCheck)
        .map_err(|error| super::bad(error.to_string()))
}
