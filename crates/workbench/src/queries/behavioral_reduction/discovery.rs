// SPDX-License-Identifier: MPL-2.0
use model_workbench_core::{
    BindingStrategy, Meter, ProjectionCutoff, Query, ReductionDecline, ReductionPlanOutcome,
};

use super::{ReducedSafetyCheck, counterexample::finish_check, payload_lifting_cutoff};
use crate::elaborate::{Elaboration, SelectedQuery, with_class_partitions};
use crate::{Diagnostic, DiagnosticKind, Document};

/// A proposal is never a certificate. Only the check can establish a verdict.
#[derive(Debug)]
pub enum ClassDiscovery<'a> {
    /// No eligible proposal. The scan did not run a check.
    NoCandidates { work: u64 },
    /// The scan exhausted the allowance. Discard any partial classes.
    DiscoveryCutoff { work: u64 },
    /// A per-group eligibility check stopped before traversal.
    ScreeningCutoff { work: u64, phase: ProjectionCutoff },
    /// A proposed exchange could not be lifted to the lowered domains.
    /// Total work includes discovery.
    LiftingDeclined {
        proposed: Vec<(&'a str, Vec<&'a str>)>,
        discovery_work: u64,
        work: u64,
        detail: Diagnostic,
    },
    /// Includes planning cutoffs and Core certificate refusals
    /// (ProjectionOutcome::Unsupported). Inspect the outcome before use.
    Attempt {
        proposed: Vec<(&'a str, Vec<&'a str>)>,
        /// Already included in the check's total work.
        discovery_work: u64,
        check: Box<ReducedSafetyCheck>,
    },
}

/// Experiment on a fixed state invariant. Charge one unit per visited syntax
/// node, enum and considered variant. A single meter covers discovery, lifting,
/// certification, indexed traversal and replay. Never retry a declined search.
///
/// This heuristic considers unmentioned nullary variants in directly used
/// enums of at most 32 atoms. It tries one class per sort in sorted order,
/// with at most 16 adjacent exchanges in total. It can miss valid classes.
/// With multiple proposals, inspect each group before the search. A swap
/// can also rename a retained payload, making that group unusable even
/// when another group is independent. Screening work is part of discovery.
/// Invalid models and unsupported query kinds return diagnostics.
pub fn study_discovered_classes<'a>(
    document: &'a Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<ClassDiscovery<'a>, Diagnostic> {
    let meter = Meter::new(Some(work_limit));
    let declarations = Elaboration::read(document.tree.root())?;
    let (selected, candidates) = declarations.select_with_candidates(scenario, property, &meter)?;
    discover(
        document,
        scenario,
        property,
        &declarations,
        &selected,
        candidates,
        &meter,
    )
}

fn discover<'a>(
    document: &Document,
    scenario: &str,
    property: &str,
    declarations: &Elaboration<'a>,
    selected: &crate::elaborate::Selection,
    candidates: Option<Vec<(&'a str, Vec<&'a str>)>>,
    meter: &Meter,
) -> Result<ClassDiscovery<'a>, Diagnostic> {
    let SelectedQuery::Behavior {
        model,
        query: query @ Query::Invariant(_),
    } = &selected.plan
    else {
        return Err(super::unsupported());
    };
    if selected.constants.iter().any(|(_, value)| value.is_none()) {
        return Err(super::unsupported());
    }
    let work = meter.work();
    let Some(mut proposed) = candidates else {
        return Ok(ClassDiscovery::DiscoveryCutoff { work });
    };
    // With no axes, Core checks only the state layout. Sets and maps
    // cannot form an ordered key, even when projection omits those slots.
    // Discard unusable proposals before lifting or starting any search.
    if !proposed.is_empty() {
        match model.ordered_orbit_plan(&[], meter) {
            Err(model_workbench_core::Diagnostic::WorkLimit) => {
                return Ok(ClassDiscovery::DiscoveryCutoff { work: meter.work() });
            }
            Err(model_workbench_core::Diagnostic::InvalidRead) => {
                return Ok(ClassDiscovery::NoCandidates { work: meter.work() });
            }
            // Leave other failures to the actual certificate and its diagnostics.
            _ => {}
        }
    }
    let work = meter.work();
    if proposed.len() > 1 {
        let mut kept = Vec::new();
        for (sort, members) in &proposed {
            let inspection = with_class_partitions(
                declarations,
                model,
                &[(*sort, members.as_slice())],
                meter,
                |partitions, lifts| {
                    model
                        .inspect_fixed_projected_ordered_classes(query, partitions, lifts, meter)
                        .outcome
                },
            );
            match inspection {
                Ok(ReductionPlanOutcome::Declined(ReductionDecline::SymmetryLift)) => continue,
                Ok(ReductionPlanOutcome::Cutoff(phase)) => {
                    return Ok(ClassDiscovery::ScreeningCutoff {
                        work: meter.work(),
                        phase,
                    });
                }
                Err(error) if error.kind == DiagnosticKind::Cutoff => {
                    return Ok(ClassDiscovery::ScreeningCutoff {
                        work: meter.work(),
                        phase: ProjectionCutoff::Planning,
                    });
                }
                Err(detail) if detail.kind == DiagnosticKind::Unsupported => {
                    return Ok(ClassDiscovery::LiftingDeclined {
                        proposed,
                        discovery_work: work,
                        work: meter.work(),
                        detail,
                    });
                }
                Err(error) => return Err(error),
                Ok(ReductionPlanOutcome::Ready { .. }) => kept.push((*sort, members.clone())),
                // Keep other refusals and model errors on the normal path.
                Ok(_) => {
                    kept = proposed.clone();
                    break;
                }
            }
        }
        proposed = kept;
    }
    let work = meter.work();
    if proposed.is_empty() {
        return Ok(ClassDiscovery::NoCandidates { work });
    }
    let groups = proposed
        .iter()
        .map(|(sort, members)| (*sort, members.as_slice()))
        .collect::<Vec<_>>();
    let planned =
        with_class_partitions(declarations, model, &groups, meter, |partitions, lifts| {
            model.check_fixed_projected_ordered_classes_with_bindings(
                query,
                partitions,
                lifts,
                meter,
                BindingStrategy::Membership,
                None,
            )
        });
    let projection = match planned {
        Err(error) if error.kind == DiagnosticKind::Cutoff => payload_lifting_cutoff(meter),
        Err(detail) if detail.kind == DiagnosticKind::Unsupported => {
            return Ok(ClassDiscovery::LiftingDeclined {
                proposed,
                discovery_work: work,
                work: meter.work(),
                detail,
            });
        }
        result => result?,
    };
    let check = finish_check(document, scenario, property, selected, projection, true)?;
    Ok(ClassDiscovery::Attempt {
        proposed,
        discovery_work: work,
        check: Box::new(check),
    })
}

/// The caller decides whether representatives can answer the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SafetyGoal {
    Labeled,
    Verdict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrdinaryReason {
    Labeled,
    SmallLayout,
    RelationalAction,
    NoClass,
}

/// Experimental dispatch for one fixed invariant. Ordinary evidence retains
/// its normal contract (verify exported traces separately). Discovery work
/// precedes and is included in the ordinary report's total work.
#[derive(Debug)]
pub enum SafetySelection<'a> {
    Ordinary {
        reason: OrdinaryReason,
        discovery_work: u64,
        report: Box<crate::CheckReport>,
    },
    Projection {
        /// Included in both analysis work and total work.
        discovery_work: u64,
        check: Box<ReducedSafetyCheck>,
    },
    Classes(ClassDiscovery<'a>),
}

/// Compare three routes without running a second traversal. The thresholds
/// are pilot hypotheses. A refusal or cutoff never starts another engine.
pub fn study_safety_selection<'a>(
    document: &'a Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
    goal: SafetyGoal,
) -> Result<SafetySelection<'a>, Diagnostic> {
    let declarations = Elaboration::read(document.tree.root())?;
    let meter = Meter::new(Some(work_limit));
    let direct = if goal == SafetyGoal::Labeled {
        Some(OrdinaryReason::Labeled)
    } else {
        None
    };
    let (selected, candidates) = if direct.is_some() {
        (
            declarations.select(scenario, property, model_workbench_core::StorageMode::Auto)?,
            None,
        )
    } else {
        declarations.select_with_candidates(scenario, property, &meter)?
    };
    let SelectedQuery::Behavior {
        model,
        query: query @ Query::Invariant(_),
    } = &selected.plan
    else {
        return Err(super::unsupported());
    };
    if selected.constants.iter().any(|(_, value)| value.is_none()) {
        return Err(super::unsupported());
    }
    let reason = if let Some(reason) = direct {
        reason
    } else {
        let work = match discover(
            document,
            scenario,
            property,
            &declarations,
            &selected,
            candidates,
            &meter,
        )? {
            ClassDiscovery::NoCandidates { work } => work,
            other => return Ok(SafetySelection::Classes(other)),
        };
        // A single collection can encode many independent choices. Conversely
        // an untouched flag need not expand a single-initial-state graph.
        let layout = model.varying_layout();
        if layout.is_some_and(|(fields, combinations)| fields > 4 || combinations >= 256) {
            // No traversal has started. The class-free checker owns a separate
            // meter, so pass only the unspent allowance and restore the prefix
            // even on planning, traversal and replay cutoffs.
            let mut projection = model.study_fixed_safety_projection(query, work_limit - work);
            projection.stats.work += work;
            projection.analysis_work += work;
            let checked = finish_check(document, scenario, property, &selected, projection, true)?;
            return Ok(SafetySelection::Projection {
                discovery_work: work,
                check: Box::new(checked),
            });
        }
        if layout.is_none() {
            OrdinaryReason::RelationalAction
        } else if work == 0 {
            OrdinaryReason::SmallLayout
        } else {
            OrdinaryReason::NoClass
        }
    };
    let discovery_work = meter.work();
    let selection = crate::report::selection(&selected, scenario, property);
    let options = crate::CheckOptions {
        work_limit: Some(work_limit),
        ..Default::default()
    };
    let report =
        super::super::run_selected(document, selected, selection, None, &options, &meter, None)?;
    Ok(SafetySelection::Ordinary {
        reason,
        discovery_work,
        report: Box::new(report),
    })
}
