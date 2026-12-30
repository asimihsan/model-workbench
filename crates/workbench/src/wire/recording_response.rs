//! Observe finite obligations on an independently replayed model path.

use model_workbench_protocol::{
    WorkUnits,
    recording::{
        RecordingCompletion, RecordingContinuation, RecordingContinuationOutcome,
        RecordingResponse, RecordingResponseKind, SavedRecordingCheck,
        operations::OperationRecordingOutcome,
    },
    strict_json::binding_shapes,
};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use crate::{
    Binding, CompatiblePath, ContinuationOutcome, Diagnostic, DiagnosticKind, Document,
    ReplayOptions, SessionError, SessionModel,
};

pub(super) fn execute(
    document: &Document,
    recording_report: &str,
    property: &str,
    grounding: Json,
    work_limit: u64,
) -> Result<Json, Diagnostic> {
    let (compatible, grounding) = decode_input(document, recording_report, grounding)?;
    let model = SessionModel::prepare(document, &compatible.scenario, &compatible.property)?;
    let instance = model.bind(Some(&compatible.instance), work_limit)?;
    let setup_work = instance.setup_work();
    let observed = instance
        .observe_compatible_response_with_budget(
            document,
            &compatible,
            property,
            &grounding,
            work_limit - setup_work,
        )
        .map_err(|error| match error {
            SessionError::Diagnostic(diagnostic) | SessionError::InvalidCall(diagnostic) => {
                diagnostic
            }
            error => Diagnostic::new(DiagnosticKind::InvalidReplay, error.to_string()),
        })?;
    Ok(serde_json::to_value(RecordingResponse {
        kind: RecordingResponseKind::RecordingResponse,
        source_sha256: observed.source_sha256,
        scenario: observed.scenario,
        path_property: compatible.property,
        recording_report_sha256: report_digest(recording_report),
        property: observed.property,
        grounding: observed.grounding,
        obligations: observed.obligations,
        observed_states: observed.observed_states,
        cutoff: observed.cutoff,
        setup_work: WorkUnits(setup_work),
        replay_work: WorkUnits(observed.replay_work),
        observation_work: WorkUnits(observed.observation_work),
    })
    .expect("recording response report is serializable"))
}

pub(super) fn continue_response(
    document: &Document,
    recording_report: &str,
    property: &str,
    grounding: Json,
    trigger: u32,
    options: &ReplayOptions,
) -> Result<Json, Diagnostic> {
    let (compatible, grounding) = decode_input(document, recording_report, grounding)?;
    let work_limit = options.work_limit.unwrap_or(crate::DEFAULT_WORK_LIMIT);
    let model = SessionModel::prepare(document, &compatible.scenario, &compatible.property)?;
    let instance = model.bind(Some(&compatible.instance), work_limit)?;
    let setup_work = instance.setup_work();
    let result = instance.continue_compatible_response(
        document,
        &compatible,
        property,
        (trigger as usize, &grounding),
        &ReplayOptions {
            work_limit: Some(work_limit - setup_work),
            storage: options.storage,
        },
    )?;
    let outcome = match result.outcome {
        ContinuationOutcome::NotYetTriggered => RecordingContinuationOutcome::NotYetTriggered,
        ContinuationOutcome::Discharged => RecordingContinuationOutcome::Discharged,
        ContinuationOutcome::NoFairFailure => RecordingContinuationOutcome::NoFairFailure,
        ContinuationOutcome::FairFailure { trace } => RecordingContinuationOutcome::FairFailure {
            trace: String::from_utf8(trace).expect("the trace is encoded as JSON"),
        },
        ContinuationOutcome::Cutoff => RecordingContinuationOutcome::Cutoff,
        ContinuationOutcome::Disabled => {
            return Err(Diagnostic::new(
                DiagnosticKind::InvalidReplay,
                "no alternative edge was selected",
            ));
        }
    };
    Ok(serde_json::to_value(RecordingContinuation {
        kind: RecordingResponseKind::RecordingContinuation,
        source_sha256: compatible.source_sha256,
        scenario: compatible.scenario,
        path_property: compatible.property,
        recording_report_sha256: report_digest(recording_report),
        property: property.to_owned(),
        grounding,
        trigger: trigger as usize,
        outcome,
        setup_work: WorkUnits(setup_work),
        continuation_work: WorkUnits(result.work),
    })
    .expect("the recording continuation is serializable"))
}

fn decode_input(
    document: &Document,
    recording_report: &str,
    grounding: Json,
) -> Result<(CompatiblePath, Vec<Binding>), Diagnostic> {
    if !binding_shapes(&grounding) {
        return Err(super::bad(
            "response grounding requires an array of typed bindings",
        ));
    }
    let grounding: Vec<Binding> = serde_json::from_value(grounding)
        .map_err(|error| super::bad(format!("invalid response grounding: {error}")))?;
    let report = SavedRecordingCheck::decode(recording_report.as_bytes())
        .map_err(|error| super::bad(format!("invalid recording check report: {error}")))?;
    if report.source_sha256 != document.source_sha256() {
        return Err(Diagnostic::new(
            DiagnosticKind::InvalidReplay,
            "recording path belongs to a different model source",
        ));
    }
    if report.completion != RecordingCompletion::Complete
        || report.recording_sha256.len() != 64
        || !report
            .recording_sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(super::bad(
            "the recording report needs a complete recording and a canonical digest",
        ));
    }
    let OperationRecordingOutcome::Matched { path, .. } = report.result else {
        return Err(super::bad(
            "a matched recording with a modeled path is required",
        ));
    };
    let compatible = CompatiblePath {
        source_sha256: report.source_sha256,
        scenario: report.scenario,
        property: report.property,
        instance: report.instance,
        initial: path.initial,
        steps: path.steps,
    };
    Ok((compatible, grounding))
}

fn report_digest(report: &str) -> String {
    crate::lower_hex(&Sha256::digest(report.as_bytes()))
}
