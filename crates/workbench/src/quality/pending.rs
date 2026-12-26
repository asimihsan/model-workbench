//! Expectations for the bindings of one observed response clause.

use std::num::NonZeroU64;

use serde::Serialize;

use crate::{Diagnostic, DiagnosticKind, Judgement, ObservedCheck, Outcome, TriggerCoverage};

use super::input;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingCoverageReason {
    BindingCoverageMismatch,
    Violation,
    Cutoff,
    CheckDiagnostic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingCoverageJudgement {
    pub judgement: Judgement,
    pub reason: Option<PendingCoverageReason>,
}

/// Judge one pending-coverage expectation without invoking the checker.
///
/// The source check and its coverage remain available to the caller, including
/// any diagnostic or partial counts. Unsupported or inconsistent reports return
/// a separate input diagnostic.
pub fn judge_pending_coverage(
    observed: &ObservedCheck,
    bindings: NonZeroU64,
) -> Result<PendingCoverageJudgement, Diagnostic> {
    use Judgement::{Met, Unmet, Unresolved};
    use PendingCoverageReason::{BindingCoverageMismatch, CheckDiagnostic, Cutoff, Violation};

    if observed.trigger_coverage == TriggerCoverage::NotApplicable {
        return Err(input("pending coverage requires a temporal response"));
    }
    let judgement = |judgement, reason| Ok(PendingCoverageJudgement { judgement, reason });
    let checked = match &observed.result {
        Ok(checked) if checked.outcome == Outcome::Cutoff => {
            return judgement(Unresolved, Some(Cutoff));
        }
        Ok(checked) => checked,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            return judgement(Unresolved, Some(Cutoff));
        }
        Err(_) => return judgement(Unresolved, Some(CheckDiagnostic)),
    };
    let TriggerCoverage::Observed {
        admissible_instances: 1,
        initialized_instances: 1,
        scans,
    } = &observed.trigger_coverage
    else {
        return Err(input(
            "pending coverage requires one admissible, initialized temporal instance",
        ));
    };
    let [response] = scans.responses.as_slice() else {
        return Err(input(
            "pending coverage requires exactly one response clause",
        ));
    };
    match checked.outcome {
        Outcome::Violation if !scans.exhaustive => judgement(Unmet, Some(Violation)),
        Outcome::Holds if scans.exhaustive => {
            if response.pending == bindings.get()
                && response.immediate == 0
                && response.no_trigger == 0
            {
                judgement(Met, None)
            } else {
                judgement(Unmet, Some(BindingCoverageMismatch))
            }
        }
        _ => Err(input(
            "pending coverage received an inconsistent temporal check result",
        )),
    }
}
