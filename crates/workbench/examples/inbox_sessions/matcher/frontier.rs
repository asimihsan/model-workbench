//! Cross-check the deterministic adapter through the shared observation frontier.
use std::error::Error;

use model_workbench::{
    Binding, Diagnostic, DiagnosticKind, FrontierCall, FrontierStatus, SessionInstance, State,
};

use super::{
    Projection, Recording, difference, is_cutoff, observe_model, request_value, validate_recording,
};
use crate::receiver::{Command, Reply, Request};

pub(crate) fn verify_with_frontier(
    instance: &SessionInstance<'_>,
    projection: Projection,
    recording: &Recording,
    commands: &[Command],
    limit: u64,
) -> Result<FrontierStatus, Box<dyn Error>> {
    validate_recording(instance, projection, recording, commands)?;
    let model_observation = |state: &State| {
        observe_model(state).map_err(|error| Diagnostic {
            kind: DiagnosticKind::Unsupported,
            message: error.to_string(),
            span: None,
        })
    };
    let mut frontier = match instance.observation_frontier(limit, 32, |state| {
        let expected = model_observation(state)?;
        Ok(
            difference(projection, expected, recording.initial, None, None)
                .is_none()
                .then_some(()),
        )
    }) {
        Ok(frontier) => frontier,
        Err(failure) if is_cutoff(&failure.error) => {
            return Ok(FrontierStatus::Unresolved { step: 0 });
        }
        Err(failure) => return Err(failure.error.into()),
    };
    for checkpoint in &recording.steps {
        let candidates = candidate_calls(checkpoint.command);
        let calls = candidates
            .iter()
            .map(|(call, _)| call.clone())
            .collect::<Vec<_>>();
        let outcome = frontier.advance(&calls, |_, call, state, _| {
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
        })?;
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
