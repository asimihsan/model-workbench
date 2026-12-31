use crate::{
    CheckOptions, Diagnostic, DiagnosticKind, Document, FAIRNESS_PROBE_LIMIT, FairnessAssumptions,
    FairnessBudget, FairnessKind, FairnessRelaxation, FairnessTrace, Instance, Outcome,
    TriggerCoverage, check_with_trigger_coverage, fairness_relaxation::prepare_relaxation,
    inspect_fairness_assumptions,
};

/// One labelled edit relative to the original model, never a cumulative edit.
#[derive(Debug, Clone, Copy)]
pub struct RelaxationChange<'a> {
    pub label: &'a str,
    pub operation: FairnessRelaxation,
    /// The set of grounded obligations is identical after this edit.
    pub unchanged: bool,
}

/// Evidence for a violation. Only a verified trace can be published for replay.
#[derive(Debug)]
pub enum RelaxationReplay {
    Unstarted,
    Failed(Diagnostic),
    Verified(FairnessTrace),
}

/// Each check and its replay can run out of work independently.
#[derive(Debug)]
pub enum RelaxationResult<'a> {
    Unstarted,
    Failed(&'a Diagnostic),
    Checked {
        outcome: Outcome,
        coverage: &'a TriggerCoverage,
        /// Present only for violations.
        replay: Option<RelaxationReplay>,
        /// Exact UTF-8 model to pair with a verified replay.
        source: &'a str,
    },
}

/// Inspection precedes row zero (the baseline) and the ordered single edits.
#[derive(Debug)]
pub enum RelaxationEvent<'a> {
    Inspection(&'a FairnessAssumptions),
    Row {
        ordinal: usize,
        change: Option<RelaxationChange<'a>>,
        work: u64,
        result: RelaxationResult<'a>,
    },
}

/// Accounting for checks and replay. Inspection has its own separate limit.
#[derive(Debug)]
pub struct RelaxationSummary {
    pub comparison_partial: bool,
    pub replay_incomplete: bool,
    pub check_work: u64,
    pub verified_replay_work: u64,
    pub remaining: u64,
}

/// Inspect once, pin the selected instance, then weaken each labelled strong
/// assumption and drop each labelled assumption in declaration order.
/// Replay violations before visiting their rows. A visitor error stops the walk.
/// No result establishes what happens under combinations of edits.
pub fn visit_fairness_relaxations(
    document: &Document,
    scenario: &str,
    property: &str,
    pin: Option<&Instance>,
    inspection_limit: u64,
    limit: u64,
    mut visit: impl FnMut(RelaxationEvent<'_>) -> Result<(), Diagnostic>,
) -> Result<RelaxationSummary, Diagnostic> {
    let baseline =
        inspect_fairness_assumptions(document, scenario, property, pin, Some(inspection_limit))?;
    let changes = changes(&baseline)?;
    visit(RelaxationEvent::Inspection(&baseline))?;
    let mut evidence = FairnessBudget::new(limit);
    let mut check_work = 0;
    let mut comparison_partial = false;
    for (ordinal, change) in std::iter::once(None)
        .chain(changes.into_iter().map(Some))
        .enumerate()
    {
        let mut row = |work, result| {
            visit(RelaxationEvent::Row {
                ordinal,
                change,
                work,
                result,
            })
        };
        if comparison_partial || evidence.remaining() == 0 {
            comparison_partial = true;
            row(0, RelaxationResult::Unstarted)?;
            continue;
        }
        let derived = match change
            .map(|edit| {
                prepare_relaxation(document, scenario, property, edit.label, edit.operation)
            })
            .transpose()
        {
            Ok(model) => model,
            Err(error) => {
                comparison_partial = true;
                row(0, RelaxationResult::Failed(&error))?;
                continue;
            }
        };
        let selected = derived.as_ref().map_or(document, |(_, prepared)| prepared);
        let checked = check_with_trigger_coverage(
            selected,
            scenario,
            property,
            Some(&baseline.instance),
            &CheckOptions {
                work_limit: Some(evidence.remaining()),
                ..Default::default()
            },
        );
        evidence.charge_checks(checked.work)?;
        check_work += checked.work;

        match checked.result {
            Err(error) => {
                comparison_partial = true;
                row(checked.work, RelaxationResult::Failed(&error))?;
            }
            Ok(report) => {
                comparison_partial = report.outcome == Outcome::Cutoff;
                let replay = (report.outcome == Outcome::Violation).then(|| {
                    match evidence.recheck(selected, &report) {
                        Ok(None) => RelaxationReplay::Unstarted,
                        Ok(Some(trace)) => RelaxationReplay::Verified(trace),
                        Err(error) => RelaxationReplay::Failed(error),
                    }
                });
                row(
                    checked.work,
                    RelaxationResult::Checked {
                        outcome: report.outcome,
                        coverage: &checked.trigger_coverage,
                        replay,
                        source: selected.tree.source(),
                    },
                )?;
            }
        }
    }
    Ok(RelaxationSummary {
        comparison_partial,
        check_work,
        replay_incomplete: evidence.replay_incomplete(),
        verified_replay_work: evidence.verified_work(),
        remaining: evidence.remaining(),
    })
}

fn changes(report: &FairnessAssumptions) -> Result<Vec<RelaxationChange<'_>>, Diagnostic> {
    let count = 1 + report
        .groups
        .iter()
        .filter(|group| group.label().is_some())
        .map(|group| {
            if group.kind == FairnessKind::Strong {
                2
            } else {
                1
            }
        })
        .sum::<usize>();
    if count > FAIRNESS_PROBE_LIMIT {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!(
                "fairness relaxation allows at most {FAIRNESS_PROBE_LIMIT} rows including the baseline"
            ),
        ));
    }
    let mut changes = Vec::with_capacity(count - 1);
    for (index, group) in report.groups.iter().enumerate() {
        let Some(label) = group.label() else { continue };
        // An exact duplicate within this group still disappears when it is dropped.
        let retained = group.obligation_indices.iter().all(|obligation| {
            report.groups.iter().enumerate().any(|(other, group)| {
                other != index && group.obligation_indices.contains(obligation)
            })
        });
        if group.kind == FairnessKind::Strong {
            let weak_already_present = group.obligation_indices.iter().all(|&index| {
                let strong = &report.obligations[index];
                report.obligations.iter().any(|weak| {
                    weak.kind == FairnessKind::Weak
                        && weak.action == strong.action
                        && weak.arguments == strong.arguments
                })
            });
            changes.push(RelaxationChange {
                label,
                operation: FairnessRelaxation::Weaken,
                unchanged: retained && weak_already_present,
            });
        }
        changes.push(RelaxationChange {
            label,
            operation: FairnessRelaxation::Drop,
            unchanged: retained,
        });
    }
    Ok(changes)
}
