use serde::Deserialize;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

use crate::{
    ChoiceCompleteness, ContinuationOutcome, Diagnostic, Document, ReplayOptions, Step,
    TemporalBranchPoint, TemporalContinuationRequest, continuation_choices, continue_temporal,
};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Choices { limit: u32 },
    Check { selected: Step },
}

pub(super) fn command_shape(command: &Json) -> bool {
    let selected = &command["selected"];
    command.is_object()
        && (command["kind"] != "check"
            || (selected.is_object()
                && crate::strict_json::binding_shapes(&selected["arguments"])
                && crate::strict_json::binding_shapes(&selected["destination"])))
}

pub(super) fn execute(
    document: &Document,
    point: &TemporalBranchPoint<'_>,
    command: Command,
    options: &ReplayOptions,
) -> Result<Json, Diagnostic> {
    match command {
        Command::Choices { limit } => {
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
        Command::Check { selected } => {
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
