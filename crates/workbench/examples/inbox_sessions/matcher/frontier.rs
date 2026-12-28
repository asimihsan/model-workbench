//! Cross-check the deterministic adapter through the shared observation frontier.
use std::error::Error;

use model_workbench::{
    Binding, Diagnostic, DiagnosticKind, FrontierCall, FrontierStatus, ObservationFrontier,
    SessionError, SessionInstance, SessionStartFailure, State,
};

use super::{
    Checkpoint, Projection, Recording, difference, is_cutoff, observe_model, request_value,
    validate_recording,
};
use crate::receiver::{Command, Observation, Reply, Request};

#[path = "frontier/exhaustive.rs"]
mod exhaustive;
pub(crate) use exhaustive::run_exhaustive_controls;

#[path = "frontier/generated.rs"]
mod generated;
pub(crate) use generated::{
    replay_choice_regression, run_generated_controls, run_guidance_controls,
    run_live_retry_controls,
};

#[path = "frontier/minimize.rs"]
mod minimize;
pub(crate) use minimize::run_minimization_control;

#[cfg(test)]
#[path = "frontier/reference.rs"]
mod reference;

const ALPHABET: [Command; 8] = [
    Command::Submit(Request::First),
    Command::Submit(Request::Second),
    Command::Deliver(Request::First),
    Command::Deliver(Request::Second),
    Command::PersistMarker(Request::First),
    Command::PersistMarker(Request::Second),
    Command::Crash,
    Command::Recover,
];

pub(crate) fn verify_with_frontier(
    instance: &SessionInstance<'_>,
    projection: Projection,
    recording: &Recording,
    commands: &[Command],
    limit: u64,
) -> Result<FrontierStatus, Box<dyn Error>> {
    validate_recording(instance, projection, recording, commands)?;
    let mut frontier = match start_frontier(instance, projection, recording.initial, limit) {
        Ok(frontier) => frontier,
        Err(failure) if is_cutoff(&failure.error) => {
            return Ok(FrontierStatus::Unresolved { step: 0 });
        }
        Err(failure) => return Err(failure.error.into()),
    };
    for checkpoint in &recording.steps {
        let candidates = candidate_calls(checkpoint.command);
        let outcome = observe_checkpoint(&mut frontier, projection, checkpoint, &candidates)?;
        if !matches!(outcome, FrontierStatus::Compatible { .. }) {
            return Ok(outcome);
        }
    }
    if let Some(path) = frontier.example_path() {
        if recording.steps.len() < commands.len() {
            return Ok(FrontierStatus::Unresolved {
                step: recording.steps.len() + 1,
            });
        }
        if let Err(error) = instance.verify_compatible_path(&path, limit) {
            if is_cutoff(&error) {
                return Ok(FrontierStatus::Unresolved {
                    step: recording.steps.len(),
                });
            }
            return Err(error.into());
        }
    }
    Ok(frontier.status())
}

fn model_observation(state: &State) -> Result<Observation, Diagnostic> {
    observe_model(state).map_err(|error| Diagnostic {
        kind: DiagnosticKind::Unsupported,
        message: error.to_string(),
        span: None,
    })
}

fn start_frontier<'a>(
    instance: &'a SessionInstance<'_>,
    projection: Projection,
    observation: Observation,
    limit: u64,
) -> Result<ObservationFrontier<'a, ()>, SessionStartFailure> {
    instance.observation_frontier(limit, 32, |state| {
        let expected = model_observation(state)?;
        Ok(difference(projection, expected, observation, None, None)
            .is_none()
            .then_some(()))
    })
}

fn observe_checkpoint(
    frontier: &mut ObservationFrontier<'_, ()>,
    projection: Projection,
    checkpoint: &Checkpoint,
    candidates: &[(FrontierCall, Reply)],
) -> Result<FrontierStatus, SessionError> {
    let calls = candidates
        .iter()
        .map(|(call, _)| call.clone())
        .collect::<Vec<_>>();
    frontier.advance(&calls, |_, call, state, _| {
        let reply = candidates
            .iter()
            .find(|(candidate, _)| candidate == call)
            .map(|(_, reply)| *reply);
        let expected = model_observation(state)?;
        Ok(difference(
            projection,
            expected,
            checkpoint.observed,
            reply,
            Some(checkpoint.reply),
        )
        .is_none()
        .then_some(()))
    })
}

fn candidate_calls(command: Command) -> Vec<(FrontierCall, Reply)> {
    let named = |name: &'static str, request: Option<Request>| {
        FrontierCall::named(
            name,
            request.map(|request| Binding::new("r", request_value(request))),
        )
    };
    match command {
        Command::Submit(r) => vec![(named("submit", Some(r)), Reply::Submitted(r))],
        Command::Deliver(r) => vec![
            (named("commit", Some(r)), Reply::Applied(r)),
            (named("apply", Some(r)), Reply::EffectOnly(r)),
            (named("duplicate", Some(r)), Reply::Duplicate(r)),
        ],
        Command::PersistMarker(r) => vec![(named("recordMarker", Some(r)), Reply::MarkerStored(r))],
        Command::Crash => vec![(named("crash", None), Reply::Crashed)],
        Command::Recover => vec![(named("recover", None), Reply::Recovered)],
    }
}
