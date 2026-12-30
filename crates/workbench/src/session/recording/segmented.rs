//! Compare an observed command at the completion of its modeled operation.
use model_workbench_core as core;
use model_workbench_protocol::recording::operations::{
    Operation, OperationMapping, OperationRecordingCheck, OperationRecordingSchema,
};

use super::mapping::{check_expanded_size, ground_call, validate_action_arguments, validate_field};
use super::{
    ObservationMapping, RecordedCommand, assess, decode_recording, digest, fields_match, input,
};
use crate::session::{
    FrontierCall, FrontierStatus, ObservationFrontier, OperationObservation, OperationPhase,
    SessionError, SessionModel,
};
use crate::{Diagnostic, DiagnosticKind, Document, STUTTER_ACTION, State, WorkUnits};

/// Check a normalized recording where selected external commands span bounded
/// modeled operations. Reply rules apply to the modeled completion state.
pub fn check_operation_recording(
    document: &Document,
    scenario: &str,
    mapping_bytes: &[u8],
    recording_bytes: &[u8],
    work_limit: u64,
) -> Result<OperationRecordingCheck, Diagnostic> {
    let mapping =
        OperationMapping::decode(mapping_bytes).map_err(|error| input(error.to_string()))?;
    let recording = decode_recording(recording_bytes).map_err(|error| input(error.to_string()))?;
    let mapping_sha256 = digest(mapping_bytes);
    let observations = &mapping.observations;
    if mapping_sha256 != recording.mapping_sha256
        || recording.mapping_revision != observations.revision
    {
        return Err(input("recording mapping digest or revision differs"));
    }
    if recording.source_sha256 != document.source_sha256() || recording.scenario != scenario {
        return Err(input("recording source or scenario differs"));
    }
    let model = SessionModel::prepare(document, scenario, &recording.property)?;
    let (result, work) = assess(
        &model,
        observations,
        &mapping.operations,
        &recording,
        work_limit,
    )?;
    Ok(OperationRecordingCheck {
        schema: OperationRecordingSchema::V1,
        source_sha256: recording.source_sha256,
        scenario: recording.scenario,
        property: recording.property,
        instance: recording.instance,
        implementation_revision: recording.implementation_revision,
        mapping_revision: mapping.observations.revision,
        mapping_sha256,
        recording_sha256: digest(recording_bytes),
        completion: recording.completion,
        work_limit: WorkUnits(work_limit),
        work: WorkUnits(work),
        result,
    })
}

pub(super) fn validate_operations(
    model: &SessionModel,
    mapping: &ObservationMapping,
    operations: &[Operation],
    meter: &core::Meter,
) -> Result<(), Diagnostic> {
    for operation in operations {
        let entry = mapping
            .commands
            .iter()
            .find(|entry| entry.command == operation.command)
            .ok_or_else(|| input("operation lacks an observation entry"))?;
        for action in &operation.internal {
            if action.action == STUTTER_ACTION {
                return Err(input("an internal action must be named"));
            }
            validate_action_arguments(model, &action.action, &action.arguments, &entry.parameters)?;
        }
        for field in &operation.complete_when {
            validate_field(model, field, meter)?;
        }
    }
    Ok(())
}

pub(super) fn assess_command(
    frontier: &mut ObservationFrontier<'_, Option<usize>>,
    operation: Option<&Operation>,
    step: &RecordedCommand,
    choices: &[FrontierCall],
    mut assess_destination: impl FnMut(usize, &FrontierCall, &State) -> Result<bool, Diagnostic>,
) -> Result<FrontierStatus, SessionError> {
    let choice = |call: &FrontierCall| {
        choices
            .iter()
            .position(|candidate| candidate == call)
            .ok_or_else(|| input("unknown mapped frontier call"))
    };
    let Some(operation) = operation else {
        return frontier.advance(choices, |_, call, state, _| {
            Ok(assess_destination(choice(call)?, call, state)?.then_some(None))
        });
    };
    if let Err(error) = check_expanded_size(
        step,
        operation
            .internal
            .iter()
            .flat_map(|action| &action.arguments),
    ) {
        return if error.kind == DiagnosticKind::Cutoff {
            let FrontierStatus::Compatible { step, .. } = frontier.status() else {
                return Ok(frontier.status());
            };
            Ok(FrontierStatus::Unresolved { step: step + 1 })
        } else {
            Err(error.into())
        };
    }
    let mut internal = Vec::new();
    for action in &operation.internal {
        let call = ground_call(&action.action, &action.arguments, step);
        if !internal.contains(&call) {
            internal.push(call);
        }
    }
    frontier.advance_operation(
        choices,
        &internal,
        operation.internal_steps,
        |phase, _, call, state, entry| {
            let entry = match phase {
                OperationPhase::Entry => choice(call)?,
                OperationPhase::Internal => {
                    entry.ok_or_else(|| input("operation lacks an entry action"))?
                }
            };
            if !fields_match(state, &operation.complete_when) {
                return Ok(OperationObservation::Pending(Some(entry)));
            }
            Ok(OperationObservation::Finished(
                assess_destination(entry, &choices[entry], state)?.then_some(None),
            ))
        },
    )
}
