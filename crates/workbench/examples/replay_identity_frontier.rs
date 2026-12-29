//! Check the independently captured Replay Identity SQLite recording through Rust.
use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

use model_workbench::{
    DEFAULT_WORK_LIMIT as LIMIT, Diagnostic, DiagnosticKind, SessionError, SessionInstance,
    SessionModel, prepare,
};
use model_workbench_conformance::{choices, deletions};
use serde::Serialize;

#[path = "replay_identity_frontier/adapter.rs"]
mod adapter;
#[path = "replay_identity_frontier/campaign.rs"]
mod campaign;
#[path = "replay_identity_frontier/evidence.rs"]
mod evidence;

use adapter::{Assessment, Outcome, assess};
use evidence::{Recording, Token};

const SOURCE: &str = include_str!("../../../examples/replay-identity/replay_identity.model");

#[derive(Serialize)]
struct Receipt<'a> {
    schema: &'static str,
    revision: &'a str,
    source_sha256: &'a str,
    recording_sha256: &'a str,
    origin_scenario: &'a str,
    origin_property: &'a str,
    verification_property: &'static str,
    bound: Assessment,
    unbound_contrast: Assessment,
    verified_controls: usize,
}

fn controls(
    bound: &SessionInstance<'_>,
    unbound: &SessionInstance<'_>,
    recording: &Recording,
) -> Result<usize, Box<dyn Error>> {
    if recording.steps.len() != 11 {
        return Err("unexpected Replay Identity experiment length".into());
    }
    let mut truncated = recording.clone();
    truncated.steps.truncate(7);
    truncated.end = None;
    let mut missing = recording.clone();
    missing.steps[7].durable = None;
    let mut partial_event = recording.clone();
    partial_event.steps[6].reply = Some(vec![Token::Word("event".into())]);
    let mut wrong_event = recording.clone();
    wrong_event.steps[6].reply = Some(vec![
        Token::Word("event".into()),
        Token::Number(1),
        Token::Number(2),
    ]);
    let mut partial_ack = recording.clone();
    partial_ack.steps[7].reply = Some(vec![Token::Word("ack".into())]);
    let mut wrong_reply = recording.clone();
    wrong_reply.steps[7].reply = Some(vec![
        Token::Word("ack".into()),
        Token::Word("accepted".into()),
    ]);
    let mut wrong_process = recording.clone();
    wrong_process.steps[4].pid = recording.initial_pid;
    let mut after_failed = recording.clone();
    after_failed.steps.truncate(8);
    after_failed.end = None;
    let mut missing_end = recording.clone();
    missing_end.end = None;
    let mut false_end = recording.clone();
    false_end.steps.truncate(10);
    let cases = [
        (bound, &truncated, LIMIT, Outcome::Unresolved, 8, "end"),
        (bound, &missing, LIMIT, Outcome::Unresolved, 8, "durable"),
        (
            bound,
            &partial_event,
            LIMIT,
            Outcome::Unresolved,
            7,
            "reply",
        ),
        (bound, &wrong_event, LIMIT, Outcome::Mismatch, 7, "reply"),
        (bound, &partial_ack, LIMIT, Outcome::Unresolved, 8, "reply"),
        (bound, &wrong_reply, LIMIT, Outcome::Mismatch, 8, "reply"),
        (
            bound,
            &wrong_process,
            LIMIT,
            Outcome::Mismatch,
            5,
            "process",
        ),
        (
            unbound,
            &after_failed,
            LIMIT,
            Outcome::Mismatch,
            8,
            "durable_and_reply",
        ),
        (bound, &missing_end, LIMIT, Outcome::Unresolved, 12, "end"),
        (bound, &false_end, LIMIT, Outcome::Mismatch, 11, "end"),
        (bound, recording, 0, Outcome::Unresolved, 0, "budget"),
    ];
    for (instance, input, limit, outcome, step, field) in cases {
        let result = assess(instance, input, limit)?;
        if (result.outcome, result.step, result.field) != (outcome, step, Some(field)) {
            return Err(format!(
                "Replay Identity control disagrees with {outcome:?} at {step} ({field})"
            )
            .into());
        }
    }
    Ok(cases.len())
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(directory), Some(revision), None) = (args.next(), args.next(), args.next()) else {
        return Err("usage: replay_identity_frontier EVIDENCE_DIRECTORY REVISION | --campaign REVISION | --replay-campaign FILE | --qualify-campaign-workers REVISION".into());
    };
    if directory == "--campaign" {
        return campaign::run(&revision);
    }
    if directory == "--replay-campaign" {
        return campaign::replay(Path::new(&revision));
    }
    if directory == "--qualify-campaign-workers" {
        return campaign::qualify_workers(&revision);
    }
    let (envelope, recording_sha256) = evidence::load(Path::new(&directory), &revision, SOURCE)?;
    let document = prepare(SOURCE)?;
    let property = "CursorWithinReplay";
    let bound_model = SessionModel::prepare(&document, "Bound", property)?;
    let unbound_model = SessionModel::prepare(&document, "Unbound", property)?;
    let bound = bound_model.bind(None, LIMIT)?;
    let unbound = unbound_model.bind(None, LIMIT)?;
    let bound_result = assess(&bound, &envelope.recording, LIMIT)?;
    let unbound_contrast = assess(&unbound, &envelope.recording, LIMIT)?;
    if envelope.finding.outcome != "matched"
        || envelope.finding.field.is_some()
        || bound_result.outcome != Outcome::Matched
        || bound_result.step != envelope.finding.position
        || unbound_contrast.outcome != Outcome::Mismatch
        || unbound_contrast.step != 8
    {
        return Err("independent Python replay and Rust frontier controls disagree".into());
    }
    // Loading the original evidence also rejects a swapped origin trace.
    let verified_controls = controls(&bound, &unbound, &envelope.recording)? + 1;
    let identity = &envelope.recording.identity;
    println!(
        "{}",
        serde_json::to_string_pretty(&Receipt {
            schema: "model-workbench/replay-identity-frontier/v1",
            revision: &revision,
            source_sha256: document.source_sha256(),
            recording_sha256: &recording_sha256,
            origin_scenario: &identity.scenario,
            origin_property: &identity.property_name,
            verification_property: property,
            bound: bound_result,
            unbound_contrast,
            verified_controls,
        })?
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            error_status(error.as_ref())
        }
    }
}

fn error_status(error: &(dyn Error + 'static)) -> ExitCode {
    let diagnostic =
        error
            .downcast_ref::<Diagnostic>()
            .or_else(|| match error.downcast_ref::<SessionError>() {
                Some(SessionError::Diagnostic(diagnostic)) => Some(diagnostic),
                _ => None,
            });
    if error.is::<campaign::UnresolvedCampaign>()
        || diagnostic.is_some_and(|diagnostic| diagnostic.kind == DiagnosticKind::Cutoff)
    {
        ExitCode::from(3)
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
#[test]
fn model_cutoffs_have_the_unresolved_exit_status() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let cutoff = match instance.observation_frontier(0, 8, |_| Ok(Some(()))) {
        Err(failure) => failure.error,
        Ok(frontier) => frontier
            .command_enabled(&[model_workbench::FrontierCall::named(
                "sendOriginalSecond",
                [],
            )])
            .unwrap_err(),
    };
    assert_eq!(error_status(&cutoff), ExitCode::from(3));
    let invalid = Diagnostic {
        kind: DiagnosticKind::InvalidReplay,
        message: "invalid recording".into(),
        span: None,
    };
    assert_eq!(error_status(&invalid), ExitCode::FAILURE);
}
