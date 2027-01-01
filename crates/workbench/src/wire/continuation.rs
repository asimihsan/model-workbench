use model_workbench_protocol::wire::continuation::ContinuationCommand;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

use crate::{
    ChoiceCompleteness, ContinuationOutcome, Diagnostic, Document, ReplayOptions,
    TemporalBranchPoint, TemporalContinuationRequest, continuation_choices, continue_temporal,
};

pub(super) fn execute(
    document: &Document,
    point: &TemporalBranchPoint<'_>,
    command: ContinuationCommand,
    options: &ReplayOptions,
) -> Result<Json, Diagnostic> {
    match command {
        ContinuationCommand::Choices { limit } => {
            let report = continuation_choices(document, point, limit as usize, options)?;
            let completeness = match report.completeness {
                ChoiceCompleteness::Complete => "complete",
                ChoiceCompleteness::Truncated => "truncated",
                ChoiceCompleteness::Cutoff => "cutoff",
            };
            Ok(json!({
                "kind": "continuation_choices", "trace_sha256": report.trace_sha256,
                "through": report.through, "choices": report.choices,
                "completeness": completeness, "work": report.work.to_string(),
            }))
        }
        ContinuationCommand::Check { selected } => {
            let request = TemporalContinuationRequest {
                trace: point.trace,
                scenario: point.scenario,
                property: point.property,
                instance: point.instance,
                through: point.through,
                selected: &selected,
            };
            let report = continue_temporal(document, &request, options)?;
            let (outcome, failure) = match report.outcome {
                ContinuationOutcome::Disabled => ("disabled", None),
                ContinuationOutcome::NotYetTriggered => ("not_yet_triggered", None),
                ContinuationOutcome::Discharged => ("discharged", None),
                ContinuationOutcome::NoFairFailure => ("no_fair_failure", None),
                ContinuationOutcome::FairFailure { trace } => (
                    "fair_failure",
                    Some(String::from_utf8(trace).expect("trace is UTF-8")),
                ),
                ContinuationOutcome::Cutoff => ("cutoff", None),
            };
            Ok(json!({
                "kind": "continuation_check", "trace_sha256": crate::lower_hex(&Sha256::digest(point.trace)),
                "through": point.through, "selected": selected, "outcome": outcome,
                "failure_trace": failure, "work": report.work.to_string(),
            }))
        }
    }
}
