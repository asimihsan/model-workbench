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
    if proposed.len() > 1 {
        let mut kept = Vec::new();
        for (sort, members) in &proposed {
            let inspection = with_class_partitions(
                &declarations,
                model,
                &[(*sort, members.as_slice())],
                &meter,
                |partitions, lifts| {
                    model
                        .inspect_fixed_projected_ordered_classes(query, partitions, lifts, &meter)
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
    let planned = with_class_partitions(
        &declarations,
        model,
        &groups,
        &meter,
        |partitions, lifts| {
            model.check_fixed_projected_ordered_classes_with_bindings(
                query,
                partitions,
                lifts,
                &meter,
                BindingStrategy::Membership,
                None,
            )
        },
    );
    let projection = match planned {
        Err(error) if error.kind == DiagnosticKind::Cutoff => payload_lifting_cutoff(&meter),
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
    let check = finish_check(document, scenario, property, &selected, projection, true)?;
    Ok(ClassDiscovery::Attempt {
        proposed,
        discovery_work: work,
        check: Box::new(check),
    })
}
