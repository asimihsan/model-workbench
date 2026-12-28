//! Turn observed runtime branch entries into a source-scoped quality result.

use std::ops::Range;

use model_workbench::{Diagnostic, DiagnosticKind, Document, Judgement, Outcome, SelectionInfo};
use serde_json::{Value, json};

use crate::{args, render};

pub(super) struct Report {
    observed: Option<Observation>,
    pub(super) diagnostic: Option<Diagnostic>,
    pub(super) work: u64,
}

struct Observation {
    selection: SelectionInfo,
    outcome: Outcome,
    states: u64,
    span: Range<usize>,
    arms: u8,
    entered: u64,
    exhaustive: bool,
}

#[cfg(feature = "branch-coverage")]
pub(super) fn inspect(
    document: &Document,
    scenario: &str,
    property: &str,
    span: Range<usize>,
    limit: u64,
) -> Result<Report, Diagnostic> {
    let attempt = model_workbench::observe_invariant_branch_attempt(
        document,
        scenario,
        property,
        span,
        Some(limit),
    );
    let (observed, diagnostic) = match attempt.result {
        Ok(branch) => {
            let check = branch.check;
            let status = match check.outcome {
                Outcome::Cutoff => Some((
                    DiagnosticKind::Cutoff,
                    "invariant branch exploration exhausted the work allowance",
                )),
                Outcome::Holds if !branch.exhaustive => Some((
                    DiagnosticKind::NoInitialState,
                    "branch coverage requires at least one initialized reachable state",
                )),
                _ => None,
            };
            (
                Some(Observation {
                    selection: check.selection,
                    outcome: check.outcome,
                    states: check.stats.states,
                    span: branch.span,
                    arms: branch.arms,
                    entered: branch.entered,
                    exhaustive: branch.exhaustive,
                }),
                status.map(|(kind, message)| Diagnostic {
                    kind,
                    message: message.into(),
                    span: None,
                }),
            )
        }
        Err(error) => (None, Some(error)),
    };
    Ok(Report {
        observed,
        diagnostic,
        work: attempt.work,
    })
}

#[cfg(not(feature = "branch-coverage"))]
pub(super) fn inspect(
    _document: &Document,
    _scenario: &str,
    _property: &str,
    _span: Range<usize>,
    _limit: u64,
) -> Result<Report, Diagnostic> {
    Err(Diagnostic {
        kind: DiagnosticKind::Unsupported,
        message: "this Workbench build does not include branch coverage".into(),
        span: None,
    })
}

impl Report {
    pub(super) fn evidence(&self) -> Value {
        let branch = self.observed.as_ref();
        json!({
            "work": self.work.to_string(),
            "work_is_lower_bound": false,
            "selection": branch.map(|branch| &branch.selection),
            "result": branch.map(|branch| {
                json!({
                    "verdict": render::verdict(branch.outcome),
                    "states": branch.states.to_string(),
                })
            }),
            "branches": branch.map(|branch| {
                json!({
                    "start": branch.span.start,
                    "end": branch.span.end,
                    "arm_count": branch.arms,
                    "entered_arms": (0..branch.arms)
                        .filter(|arm| branch.entered & (1 << arm) != 0)
                        .collect::<Vec<_>>(),
                    "exhaustive": branch.exhaustive,
                })
            }),
        })
    }

    pub(super) fn judge(
        &self,
        arms: &[u8],
    ) -> Result<(Judgement, Option<&'static str>), Diagnostic> {
        if self
            .observed
            .as_ref()
            .is_some_and(|branch| arms.iter().any(|arm| *arm >= branch.arms))
        {
            return Err(args::input(
                "a required arm is outside the selected site's arm count",
            ));
        }
        if let Some(error) = &self.diagnostic {
            return Ok(unresolved(error));
        }
        let branch = self
            .observed
            .as_ref()
            .ok_or_else(|| args::input("a branch check did not produce a coverage observation"))?;
        if branch.outcome == Outcome::Violation {
            return Ok((Judgement::Unmet, Some("violation")));
        }
        if !branch.exhaustive {
            return Err(args::input(
                "branch absence needs completed labeled exploration",
            ));
        }
        if arms.iter().any(|arm| branch.entered & (1 << arm) == 0) {
            Ok((Judgement::Unmet, Some("branch_missing")))
        } else {
            Ok((Judgement::Met, None))
        }
    }
}

pub(super) fn unresolved(error: &Diagnostic) -> (Judgement, Option<&'static str>) {
    let reason = match error.kind {
        DiagnosticKind::Cutoff => "cutoff",
        DiagnosticKind::Unsupported => "unsupported_branch",
        DiagnosticKind::NoInitialState => "no_initial_state",
        _ => "error",
    };
    (Judgement::Unresolved, Some(reason))
}
