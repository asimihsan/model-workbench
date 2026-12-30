//! Check original observation bytes using the same bounded engines as the CLI.
use crate::{Diagnostic, DiagnosticKind, Document};
use model_workbench_protocol::recording::{RECORDING_CHECK_BYTE_LIMIT, SavedRecordingCheck};
use serde::Deserialize;
use serde_json::Value as Json;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum MappingKind {
    Observation,
    Operation,
}

pub(super) fn execute(
    document: &Document,
    scenario: &str,
    kind: MappingKind,
    mapping: &str,
    recording: &str,
    work_limit: u64,
) -> Result<Json, Diagnostic> {
    let mapping = mapping.as_bytes();
    let recording = recording.as_bytes();
    let mut output = super::Capped::<RECORDING_CHECK_BYTE_LIMIT>(Vec::new());
    match kind {
        MappingKind::Observation => serde_json::to_writer(
            &mut output,
            &crate::check_recording(document, scenario, mapping, recording, work_limit)?,
        ),
        MappingKind::Operation => serde_json::to_writer(
            &mut output,
            &crate::check_operation_recording(document, scenario, mapping, recording, work_limit)?,
        ),
    }
    .map_err(|_| {
        Diagnostic::new(
            DiagnosticKind::Cutoff,
            "recording report exceeds size limit",
        )
    })?;
    let bytes = output.0;
    // Every returned check must also be consumable as saved evidence.
    SavedRecordingCheck::decode(&bytes).map_err(|error| super::bad(error.to_string()))?;
    serde_json::from_slice(&bytes).map_err(|error| super::bad(error.to_string()))
}
