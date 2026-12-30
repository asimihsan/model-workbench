//! Explain the same pre-traversal plan used by a reduced safety check.

use model_workbench_core::{
    Meter, ProjectionCutoff, Query, ReductionPlan, ReductionPlanOutcome, StorageMode,
};

use crate::elaborate::{Elaboration, SelectedQuery, Selection, with_class_partitions};
use crate::{Diagnostic, DiagnosticKind, Document};

pub use model_workbench_core::ReductionDecline;

#[derive(Debug)]
pub struct ReducedSearchPlan {
    pub decision: ReductionDecision,
    pub work: u64,
}

#[derive(Debug)]
pub enum ReductionDecision {
    Ready {
        required_state: Vec<String>,
        omitted_state: Vec<String>,
    },
    Declined {
        reason: ReductionDecline,
        detail: Option<Diagnostic>,
    },
    Cutoff(ProjectionCutoff),
    NoAdmissibleConfiguration,
    Error(Diagnostic),
}

/// Inspect the requested explicit reduction through its planning boundary.
/// A ready plan admits reduced traversal. The inspection visits no states.
pub fn inspect_reduced_safety(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
) -> Result<ReducedSearchPlan, Diagnostic> {
    inspect_reduced_safety_with_analysis_limit(
        document, scenario, property, groups, work_limit, None,
    )
}

/// Inspect an explicit dependency cap without changing the total work allowance.
pub fn inspect_reduced_safety_with_analysis_limit(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
    analysis_work_limit: Option<u64>,
) -> Result<ReducedSearchPlan, Diagnostic> {
    let declarations = Elaboration::read(document.tree.root())?;
    let selected = declarations.select(scenario, property, StorageMode::Auto)?;
    let SelectedQuery::Behavior {
        model,
        query: query @ Query::Invariant(_),
    } = &selected.plan
    else {
        return Ok(declined(ReductionDecline::QueryKind));
    };
    if groups.is_empty() {
        return Ok(named(
            &selected,
            match analysis_work_limit {
                Some(cap) => model
                    .inspect_fixed_safety_projection_with_analysis_limit(query, work_limit, cap),
                None => model.inspect_fixed_safety_projection(query, work_limit),
            },
        ));
    }

    if selected.constants.iter().any(|(_, value)| value.is_none()) {
        return Ok(declined(ReductionDecline::FixedConfiguration));
    }

    let meter = Meter::new(Some(work_limit));
    let planned =
        with_class_partitions(&declarations, model, groups, &meter, |partitions, lifts| {
            named(
                &selected,
                match analysis_work_limit {
                    Some(cap) => model.inspect_fixed_projected_ordered_classes_with_analysis_limit(
                        query, partitions, lifts, &meter, cap,
                    ),
                    None => model
                        .inspect_fixed_projected_ordered_classes(query, partitions, lifts, &meter),
                },
            )
        });
    let error = match planned {
        Ok(result) => return Ok(result),
        Err(error) => error,
    };
    let decision = match error.kind {
        DiagnosticKind::Cutoff => ReductionDecision::Cutoff(ProjectionCutoff::Planning),
        DiagnosticKind::Unsupported => ReductionDecision::Declined {
            reason: ReductionDecline::SymmetryClass,
            detail: Some(error),
        },
        _ => ReductionDecision::Error(error),
    };
    Ok(ReducedSearchPlan {
        decision,
        work: meter.work(),
    })
}

fn declined(reason: ReductionDecline) -> ReducedSearchPlan {
    ReducedSearchPlan {
        decision: ReductionDecision::Declined {
            reason,
            detail: None,
        },
        work: 0,
    }
}

fn named(selection: &Selection, plan: ReductionPlan) -> ReducedSearchPlan {
    let decision = match plan.outcome {
        ReductionPlanOutcome::Ready { retained_slots } => {
            let (required, omitted): (Vec<_>, Vec<_>) = selection
                .variables
                .iter()
                .enumerate()
                .partition(|(index, _)| retained_slots.binary_search(index).is_ok());
            ReductionDecision::Ready {
                required_state: required.into_iter().map(|(_, name)| name.clone()).collect(),
                omitted_state: omitted.into_iter().map(|(_, name)| name.clone()).collect(),
            }
        }
        ReductionPlanOutcome::Declined(reason) => ReductionDecision::Declined {
            reason,
            detail: match reason {
                // The dependency audit stops at the first relational step
                // in the lowered declaration order.
                ReductionDecline::TransitionForm => selection
                    .actions
                    .iter()
                    .find(|action| action.is_relational)
                    .map(|action| {
                        Diagnostic::new(
                            DiagnosticKind::Unsupported,
                            format!("Action {} uses a relational transition.", action.name),
                        )
                    }),
                _ => None,
            },
        },
        ReductionPlanOutcome::Cutoff(phase) => ReductionDecision::Cutoff(phase),
        ReductionPlanOutcome::NoAdmissibleConfiguration => {
            ReductionDecision::NoAdmissibleConfiguration
        }
        ReductionPlanOutcome::Invalid(error) => {
            ReductionDecision::Error(super::super::invalid(error))
        }
        ReductionPlanOutcome::Evaluation(error) => {
            ReductionDecision::Error(super::super::evaluation(error, plan.work))
        }
    };
    ReducedSearchPlan {
        decision,
        work: plan.work,
    }
}
