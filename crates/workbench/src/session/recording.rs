//! Compare normalized external recordings against their exact model selection.
mod mapping;

use model_workbench_core as core;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use super::{FrontierCall, FrontierStatus, SessionError, SessionInstance, SessionModel};
use crate::{Diagnostic, DiagnosticKind, Document, STUTTER_ACTION, Witness, WorkUnits};
use mapping::{
    calls, candidate, fields_match, has_required, reply_in, validate_arguments, validate_mapping,
    validate_observation,
};
pub use model_workbench_protocol::recording::*;

pub const RECORDING_BYTE_LIMIT: usize = 256 * 1024;
pub const OBSERVATION_MAPPING_BYTE_LIMIT: usize = 64 * 1024;

const FRONTIER_WIDTH: usize = 256;
const MAX_STEPS: usize = 256;
const EXPECTED_EXAMPLES: usize = 8;

/// Verify one normalized recording under a shared work allowance.
/// The scenario is selected explicitly by the caller. The recording selects
/// a declared behavioral invariant and one configuration in that scenario.
pub fn check_recording(
    document: &Document,
    scenario: &str,
    mapping_bytes: &[u8],
    recording_bytes: &[u8],
    work_limit: u64,
) -> Result<RecordingCheck, Diagnostic> {
    let mapping_doc = read(mapping_bytes, OBSERVATION_MAPPING_BYTE_LIMIT)?;
    let recording_doc = read(recording_bytes, RECORDING_BYTE_LIMIT)?;
    if !mapping_shape(&mapping_doc) || !recording_shape(&recording_doc) {
        return Err(input("invalid recording or mapping object shape"));
    }
    let mapping: ObservationMapping = typed(mapping_doc)?;
    let recording: ExternalRecording = typed(recording_doc)?;
    let mapping_sha256 = digest(mapping_bytes);
    if mapping_sha256 != recording.mapping_sha256 || recording.mapping_revision != mapping.revision
    {
        return Err(input("recording mapping digest or revision differs"));
    }
    if recording.source_sha256 != document.source_sha256() || recording.scenario != scenario {
        return Err(input("recording source or scenario differs"));
    }
    if recording.implementation_revision.is_empty() || recording.steps.len() > MAX_STEPS {
        return Err(input("recording revision or step inventory is invalid"));
    }
    let model = SessionModel::prepare(document, scenario, &recording.property)?;
    let (result, work) = assess(&model, &mapping, &recording, work_limit)?;
    Ok(RecordingCheck {
        schema: RecordingReportSchema::V1,
        source_sha256: recording.source_sha256,
        scenario: recording.scenario,
        property: recording.property,
        instance: recording.instance,
        implementation_revision: recording.implementation_revision,
        mapping_revision: mapping.revision,
        mapping_sha256,
        recording_sha256: digest(recording_bytes),
        completion: recording.completion,
        work_limit: WorkUnits(work_limit),
        work: WorkUnits(work),
        result,
    })
}

fn assess(
    model: &SessionModel,
    mapping: &ObservationMapping,
    recording: &ExternalRecording,
    limit: u64,
) -> Result<(RecordingOutcome, u64), Diagnostic> {
    let validation = core::Meter::new(Some(limit));
    if let Err(error) = validate_mapping(model, mapping, &validation).and_then(|()| {
        for observed in recording.initial.iter().chain(
            recording
                .steps
                .iter()
                .filter_map(|step| step.destination.as_ref()),
        ) {
            validate_observation(model, mapping, observed, &validation)?;
        }
        for step in &recording.steps {
            validate_arguments(model, &step.arguments, &validation)?;
        }
        Ok(())
    }) {
        return if error.kind == DiagnosticKind::Cutoff {
            Ok((unresolved(0, RecordingStop::Budget), validation.work()))
        } else {
            Err(error)
        };
    }
    let used = validation.work();
    let bound = match model.bind(Some(&recording.instance), limit - used) {
        Ok(bound) => bound,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            return Ok((unresolved(0, RecordingStop::Budget), limit));
        }
        Err(error) => return Err(error),
    };
    verify(&bound, mapping, recording, limit, used + bound.setup_work())
}

fn verify(
    bound: &SessionInstance<'_>,
    mapping: &ObservationMapping,
    recording: &ExternalRecording,
    limit: u64,
    used: u64,
) -> Result<(RecordingOutcome, u64), Diagnostic> {
    let Some(initial) = recording
        .initial
        .as_ref()
        .filter(|fields| has_required(mapping, fields))
    else {
        return match bound.open_with_work(limit - used) {
            Ok(session) => Ok((
                unresolved(0, RecordingStop::MissingObservation),
                used + session.work(),
            )),
            Err((error, work)) => stop_or_error(error.into(), 0, used + work),
        };
    };
    let mut examples = Vec::new();
    let mut frontier = match bound.observation_frontier(limit - used, FRONTIER_WIDTH, |state| {
        remember(&mut examples, || candidate(state, mapping, None, None));
        Ok(fields_match(state, initial).then_some(()))
    }) {
        Ok(frontier) => frontier,
        Err(failure) => return stop_or_error(failure.error, 0, used + failure.work),
    };
    if matches!(frontier.status(), FrontierStatus::Mismatch { .. }) {
        return Ok((
            RecordingOutcome::Mismatch {
                step: 0,
                observed: ComparedObservation {
                    command: None,
                    arguments: Vec::new(),
                    reply: None,
                    fields: initial.clone(),
                },
                expected_examples: examples,
            },
            used + frontier.work(),
        ));
    }
    for (index, step) in recording.steps.iter().enumerate() {
        let index = index + 1;
        let (choices, replies) = match calls(mapping, step) {
            Ok(pair) => pair,
            Err(error) if error.kind == DiagnosticKind::Cutoff => {
                return Ok((
                    unresolved(index, RecordingStop::Budget),
                    used + frontier.work(),
                ));
            }
            Err(error) => return Err(error),
        };
        let observed = step
            .destination
            .as_ref()
            .filter(|fields| has_required(mapping, fields));
        let (Some(observed), Some(reply)) = (observed, step.reply.as_deref()) else {
            return Ok((
                unresolved(index, RecordingStop::MissingObservation),
                used + frontier.work(),
            ));
        };
        examples.clear();
        let matched = frontier
            .advance(&choices, |_, call, state, _| {
                let index = choices
                    .iter()
                    .position(|choice| choice == call)
                    .ok_or_else(|| input("unknown mapped frontier call"))?;
                let name = match call {
                    FrontierCall::Named { action, .. } => action.as_str(),
                    FrontierCall::Stutter => STUTTER_ACTION,
                };
                let mut reply_matches = false;
                for rule in &replies[index] {
                    let expected_reply = reply_in(rule, state)?;
                    remember(&mut examples, || {
                        candidate(state, mapping, Some(name), Some(expected_reply))
                    });
                    reply_matches |= expected_reply == reply;
                }
                Ok((reply_matches && fields_match(state, observed)).then_some(()))
            })
            .map_err(session_error)?;
        match matched {
            FrontierStatus::Compatible { .. } => {}
            FrontierStatus::Mismatch { step: position } => {
                return Ok((
                    RecordingOutcome::Mismatch {
                        step: position,
                        observed: ComparedObservation {
                            command: Some(step.command.clone()),
                            arguments: step.arguments.clone(),
                            reply: step.reply.clone(),
                            fields: observed.clone(),
                        },
                        expected_examples: examples,
                    },
                    used + frontier.work(),
                ));
            }
            FrontierStatus::Unresolved { step } => {
                return Ok((
                    unresolved(step, RecordingStop::Budget),
                    used + frontier.work(),
                ));
            }
        }
    }
    let used = used + frontier.work();
    if recording.completion == RecordingCompletion::Interrupted {
        return Ok((
            unresolved(recording.steps.len() + 1, RecordingStop::Interrupted),
            used,
        ));
    }
    let path = frontier
        .example_path()
        .ok_or_else(|| input("compatible recording path is absent"))?;
    match bound.verify_compatible_path(&path, limit - used) {
        Ok(verification) => Ok((
            RecordingOutcome::Matched {
                steps: path.steps.len(),
                path: Witness {
                    initial: path.initial,
                    steps: path.steps,
                },
            },
            used + verification,
        )),
        Err(error) => stop_or_error(error, recording.steps.len(), limit),
    }
}

fn remember(
    examples: &mut Vec<ObservationCandidate>,
    candidate: impl FnOnce() -> ObservationCandidate,
) {
    if examples.len() < EXPECTED_EXAMPLES {
        let candidate = candidate();
        if !examples.contains(&candidate) {
            examples.push(candidate);
        }
    }
}

fn unresolved(step: usize, reason: RecordingStop) -> RecordingOutcome {
    RecordingOutcome::Unresolved { step, reason }
}

fn stop_or_error(
    error: SessionError,
    step: usize,
    work: u64,
) -> Result<(RecordingOutcome, u64), Diagnostic> {
    let error = session_error(error);
    if error.kind == DiagnosticKind::Cutoff {
        Ok((unresolved(step, RecordingStop::Budget), work))
    } else {
        Err(error)
    }
}

fn session_error(error: SessionError) -> Diagnostic {
    match error {
        SessionError::Diagnostic(error) | SessionError::InvalidCall(error) => error,
        other => input(other.to_string()),
    }
}

fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}

fn evaluation_error(error: core::Diagnostic, meter: &core::Meter) -> Diagnostic {
    if error == core::Diagnostic::WorkLimit {
        Diagnostic::new(
            DiagnosticKind::Cutoff,
            "observation validation work limit reached",
        )
    } else {
        crate::queries::evaluation(error, meter.work())
    }
}

fn digest(bytes: &[u8]) -> String {
    crate::lower_hex(&Sha256::digest(bytes))
}

fn read(bytes: &[u8], limit: usize) -> Result<Json, Diagnostic> {
    if bytes.len() > limit {
        return Err(input("recording or mapping exceeds its byte limit"));
    }
    Ok(serde_json::from_slice::<crate::strict_json::Strict>(bytes)
        .map_err(|error| input(format!("invalid recording JSON: {error}")))?
        .0)
}

fn typed<T: DeserializeOwned>(doc: Json) -> Result<T, Diagnostic> {
    serde_json::from_value(doc).map_err(|error| input(format!("invalid recording data: {error}")))
}

fn objects(value: &Json, mut valid: impl FnMut(&Json) -> bool) -> bool {
    value
        .as_array()
        .is_some_and(|array| array.iter().all(|doc| doc.is_object() && valid(doc)))
}

fn recording_shape(doc: &Json) -> bool {
    use crate::strict_json::binding_shapes;
    let optional = |field: &Json| field.is_null() || binding_shapes(field);
    doc.is_object()
        && doc["instance"].is_object()
        && binding_shapes(&doc["instance"]["bindings"])
        && optional(&doc["initial"])
        && objects(&doc["steps"], |step| {
            binding_shapes(&step["arguments"]) && optional(&step["destination"])
        })
}

fn mapping_shape(doc: &Json) -> bool {
    doc.is_object()
        && objects(&doc["fields"], |_| true)
        && objects(&doc["commands"], |command| {
            objects(&command["alternatives"], |alternative| {
                crate::strict_json::binding_shapes(&alternative["when"])
                    && objects(&alternative["arguments"], |_| true)
                    && alternative["reply"].is_object()
                    && (alternative["reply"]["kind"] != "destination"
                        || objects(&alternative["reply"]["cases"], |case| {
                            crate::strict_json::value_shapes(&case["value"])
                        }))
            })
        })
}
