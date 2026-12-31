//! Source names for the experimental fixed-scenario dependency audit.
use model_workbench_core::{
    CoupledSafetyStudy, FixedSafetyAudit, OrderedAtomPartition, PrefixTraversal, ProjectionReport,
    Query, StorageMode, TransitionReuseReport,
};

use crate::elaborate::{SelectedQuery, elaborate_with_storage};
use crate::{Diagnostic, DiagnosticKind, Document};

#[derive(Debug, PartialEq, Eq)]
pub struct SafetyDependencyAudit {
    pub property_reads: Vec<String>,
    pub possible_error_reads: Vec<String>,
    pub required_state: Vec<String>,
    pub fixed_disabled_actions: Vec<String>,
}

mod cache;
mod counterexample;
#[cfg(feature = "shared-safety-study")]
mod shared;
#[cfg(feature = "shared-safety-study")]
pub use shared::{
    SharedReducedSafetyBatch, try_check_shared_reduced_safety,
    try_check_shared_reduced_safety_with_analysis_limit,
};

mod discovery;
mod explain;
pub use counterexample::{
    ReducedCheckOptions, ReducedSafetyCheck, check_reduced_safety,
    check_reduced_safety_with_analysis_limit, check_reduced_safety_with_options,
    study_fixed_projected_counterexample,
};
pub use discovery::{
    ClassDiscovery, OrdinaryReason, SafetyGoal, SafetySelection, study_discovered_classes,
    study_safety_selection,
};
pub use explain::{
    ReducedSearchPlan, ReductionDecision, ReductionDecline, inspect_reduced_safety,
    inspect_reduced_safety_with_analysis_limit,
};

pub use cache::{
    study_fixed_projected_payload_delta_cache, study_fixed_projected_payload_empty_cache,
    study_fixed_projected_payload_empty_cache_with_limits,
    study_fixed_projected_payload_indexed_empty_cache, study_fixed_safety_projection_delta_cache,
    study_fixed_safety_projection_empty_cache,
};

/// Inspect the admitted fixed configuration of one declared state invariant.
/// None means the fixed bindings violate a model fact. The audit never
/// searches states or establishes a safety verdict.
pub fn audit_fixed_safety_dependencies(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<(Option<SafetyDependencyAudit>, u64), Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    let SelectedQuery::Behavior {
        model,
        query: query @ Query::Invariant(_),
    } = &selected.plan
    else {
        return Err(unsupported());
    };
    let (report, work) = model
        .audit_fixed_safety_reads(query, work_limit)
        .map_err(|error| {
            let kind = if error == model_workbench_core::Diagnostic::WorkLimit {
                DiagnosticKind::Cutoff
            } else {
                crate::evaluation_kind(error)
            };
            Diagnostic::new(kind, format!("dependency audit: {error:?}"))
        })?;
    let audited = match report {
        FixedSafetyAudit::Analyzed(audit) => audit,
        FixedSafetyAudit::NoAdmissibleInstance => return Ok((None, work)),
        FixedSafetyAudit::Unsupported => return Err(unsupported()),
    };
    let state_names = |slots: std::collections::BTreeSet<usize>| {
        slots
            .into_iter()
            .map(|slot| selected.variables[slot].clone())
            .collect()
    };
    Ok((
        Some(SafetyDependencyAudit {
            property_reads: state_names(audited.property_slots),
            possible_error_reads: state_names(audited.possible_diagnostic_slots),
            required_state: state_names(audited.transition_closure),
            fixed_disabled_actions: audited
                .fixed_disabled_actions
                .into_iter()
                .map(|id| selected.actions[id].name.clone())
                .collect(),
        }),
        work,
    ))
}

/// Compare the admission-only projection with ordinary fixed safety
/// checking. This experimental result counts representatives and
/// concrete generated edges separately from ordinary reports.
pub fn study_fixed_safety_projection(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<ProjectionReport, Diagnostic> {
    projected(document, scenario, property, work_limit, false)
}

/// Compare certified projection with the same quotient using ordered binding pruning.
pub fn study_fixed_safety_projected_prefix(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<ProjectionReport, Diagnostic> {
    projected(document, scenario, property, work_limit, true)
}

fn projected(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
    prune_bindings: bool,
) -> Result<ProjectionReport, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    match selected.plan {
        SelectedQuery::Behavior { model, query } => Ok(if prune_bindings {
            model.study_fixed_safety_projected_prefix(&query, work_limit)
        } else {
            model.study_fixed_safety_projection(&query, work_limit)
        }),
        _ => Err(unsupported()),
    }
}

/// Audit a swap of two nullary enum variants, including every dependent payload
/// enum. The ordinary finite graph is explored under the shared work allowance.
pub fn audit_fixed_payload_transposition(
    document: &Document,
    scenario: &str,
    property: &str,
    sort: &str,
    variants: [&str; 2],
    work_limit: u64,
) -> Result<(model_workbench_core::OrderedEquivariance, u64), Diagnostic> {
    let meter = model_workbench_core::Meter::new(Some(work_limit));
    let outcome = crate::elaborate::with_payload_transposition(
        document.tree.root(),
        scenario,
        property,
        sort,
        variants,
        &meter,
        |model, query, swaps, meter| model.study_fixed_coupled_equivariance(query, swaps, meter),
    )?;
    Ok((outcome, meter.work()))
}

/// Compare representative search only after the exact coupled audit agrees.
/// The full and reduced traversals share the given work limit.
pub fn study_fixed_payload_safety(
    document: &Document,
    scenario: &str,
    property: &str,
    sort: &str,
    variants: [&str; 2],
    work_limit: u64,
) -> Result<(CoupledSafetyStudy, u64), Diagnostic> {
    let meter = model_workbench_core::Meter::new(Some(work_limit));
    let study = crate::elaborate::with_payload_transposition(
        document.tree.root(),
        scenario,
        property,
        sort,
        variants,
        &meter,
        |model, query, swaps, meter| {
            let lifting_work = meter.work();
            let mut study = model.study_fixed_coupled_safety(query, swaps, meter)?;
            study.audit_work += lifting_work;
            Ok(study)
        },
    )?;
    Ok((study, meter.work()))
}

/// Certify a coupled payload swap in the checked finite expression fragment and
/// search its representatives without first visiting the full reachable graph.
pub fn study_fixed_certified_payload_safety(
    document: &Document,
    scenario: &str,
    property: &str,
    sort: &str,
    variants: [&str; 2],
    work_limit: u64,
) -> Result<ProjectionReport, Diagnostic> {
    let meter = model_workbench_core::Meter::new(Some(work_limit));
    crate::elaborate::with_payload_transposition(
        document.tree.root(),
        scenario,
        property,
        sort,
        variants,
        &meter,
        |model, query, swaps, meter| {
            Ok(model.study_fixed_certified_coupled_safety(query, swaps, meter))
        },
    )
}

/// Combine independently certified state projection and a coupled payload swap
/// on the same fixed state invariant.
pub fn study_fixed_projected_payload_safety(
    document: &Document,
    scenario: &str,
    property: &str,
    sort: &str,
    variants: [&str; 2],
    work_limit: u64,
) -> Result<ProjectionReport, Diagnostic> {
    let meter = model_workbench_core::Meter::new(Some(work_limit));
    crate::elaborate::with_payload_transposition(
        document.tree.root(),
        scenario,
        property,
        sort,
        variants,
        &meter,
        |model, query, swaps, meter| {
            Ok(model.study_fixed_projected_coupled_safety(query, swaps, meter))
        },
    )
}

/// Study certified symmetry classes on the dependency-projected state.
/// Select one class of distinct nullary variants per enum. The full typed
/// transitions must respect each class, including any nested payloads.
pub fn study_fixed_projected_payload_classes(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
) -> Result<ProjectionReport, Diagnostic> {
    let meter = model_workbench_core::Meter::new(Some(work_limit));
    match crate::elaborate::with_payload_classes(
        document.tree.root(),
        scenario,
        property,
        groups,
        &meter,
        |model, query, partitions, lifts, meter| {
            model.study_fixed_projected_ordered_classes(query, partitions, lifts, meter)
        },
    ) {
        Err(error) if error.kind == DiagnosticKind::Cutoff => Ok(payload_lifting_cutoff(&meter)),
        result => result,
    }
}

/// Compare ordered prefix pruning with optional membership indexing under the same certified classes.
pub fn study_fixed_projected_payload_bindings(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
    index_membership: bool,
) -> Result<ProjectionReport, Diagnostic> {
    let meter = model_workbench_core::Meter::new(Some(work_limit));
    match crate::elaborate::with_payload_classes(
        document.tree.root(),
        scenario,
        property,
        groups,
        &meter,
        |model, query, partitions, lifts, meter| {
            model.study_fixed_projected_ordered_class_bindings(
                query,
                partitions,
                lifts,
                meter,
                index_membership,
            )
        },
    ) {
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            let mut report = payload_lifting_cutoff(&meter);
            report.binding_counts = Some(Default::default());
            Ok(report)
        }
        result => result,
    }
}

/// Count repeated concrete action inputs on the certified projected traversal.
/// Observation caps may leave counts incomplete or unavailable.
pub fn study_fixed_projected_payload_reuse(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
) -> Result<model_workbench_core::ProjectedTransitionReuseReport, Diagnostic> {
    use model_workbench_core::ProjectedTransitionReuseReport;

    let meter = model_workbench_core::Meter::new(Some(work_limit));
    match crate::elaborate::with_payload_classes(
        document.tree.root(),
        scenario,
        property,
        groups,
        &meter,
        |model, query, partitions, lifts, meter| {
            model.study_fixed_projected_ordered_class_reuse(query, partitions, lifts, meter)
        },
    ) {
        Err(error) if error.kind == DiagnosticKind::Cutoff => Ok(ProjectedTransitionReuseReport {
            reference: payload_lifting_cutoff(&meter),
            counts: None,
        }),
        result => result,
    }
}

fn payload_lifting_cutoff(meter: &model_workbench_core::Meter) -> ProjectionReport {
    use model_workbench_core::{ProjectionCutoff, ProjectionOutcome, Stats, Verdict};
    ProjectionReport {
        outcome: ProjectionOutcome::Checked(Verdict::Cutoff),
        stats: Stats {
            work: meter.work(),
            ..Stats::default()
        },
        analysis_work: meter.work(),
        replay_work: 0,
        binding_counts: None,
        binding_execution: None,
        cache_execution: None,
        cutoff: Some(ProjectionCutoff::Planning),
    }
}

/// Study ordered state symmetry over explicitly selected anonymous signature sorts.
/// The Core certifier must accept the exact fixed scenario and state invariant.
pub fn study_fixed_ordered_safety(
    document: &Document,
    scenario: &str,
    property: &str,
    sorts: &[&str],
    work_limit: u64,
) -> Result<ProjectionReport, Diagnostic> {
    use std::collections::BTreeSet;

    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    let SelectedQuery::Behavior {
        model,
        query: query @ Query::Invariant(_),
    } = selected.plan
    else {
        return Err(ordered_unsupported("the query is not a state invariant"));
    };
    if selected.constants.iter().any(|(_, value)| value.is_none()) {
        return Err(ordered_unsupported("all scenario constants must be fixed"));
    }
    if sorts.is_empty() {
        return Err(ordered_unsupported(
            "select at least one anonymous signature",
        ));
    }

    let mut unique = BTreeSet::new();
    let mut classes = Vec::with_capacity(sorts.len());
    for &sort in sorts {
        let names = selected
            .atoms
            .get(sort)
            .filter(|names| {
                !names.is_empty()
                    && names
                        .iter()
                        .enumerate()
                        .all(|(index, name)| name == &format!("@{sort}#{index}"))
            })
            .ok_or_else(|| ordered_unsupported(format!("{sort} must be an anonymous signature")))?;
        if !unique.insert(sort) {
            return Err(ordered_unsupported(format!("duplicate signature {sort}")));
        }
        classes.push(vec![0; names.len()]);
    }
    let partitions = sorts
        .iter()
        .zip(&classes)
        .map(|(sort, classes)| OrderedAtomPartition { sort, classes })
        .collect::<Vec<_>>();
    Ok(model.study_fixed_ordered_safety(&query, &partitions, work_limit))
}

fn ordered_unsupported(reason: impl std::fmt::Display) -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Unsupported,
        format!("ordered symmetry study: {reason}"),
    )
}

/// Measure ordered binding pruning for one fixed state invariant.
pub fn study_fixed_safety_prefix(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<PrefixTraversal, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    let SelectedQuery::Behavior { model, query } = selected.plan else {
        return Err(prefix_unsupported());
    };
    model
        .study_fixed_safety_prefix(&query, work_limit)
        .map_err(|error| {
            Diagnostic::new(
                DiagnosticKind::InvalidReplay,
                format!("binding-prefix witness replay failed: {error:?}"),
            )
        })?
        .ok_or_else(prefix_unsupported)
}

/// Observe exact read-projection reuse without changing ordinary safety search.
pub fn study_fixed_transition_reuse(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<TransitionReuseReport, Diagnostic> {
    use model_workbench_core::{InstanceReport, InstanceStats, Meter, Stats, Verdict};

    let mut selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    let unsupported = || {
        Diagnostic::new(
            DiagnosticKind::Unsupported,
            "transition reuse requires a fixed safety query without branch observation",
        )
    };
    if cfg!(feature = "branch-observation-study")
        || selected
            .constants
            .iter()
            .any(|(_, binding)| binding.is_none())
        || !matches!(
            &selected.plan,
            SelectedQuery::Behavior {
                query: Query::Invariant(_) | Query::TransitionInvariant(_),
                ..
            }
        )
    {
        return Err(unsupported());
    }
    let meter = Meter::new(Some(work_limit));
    if let Err(error) = super::policy::configure(&mut selected, &Default::default(), false, &meter)
    {
        if error.kind != DiagnosticKind::Cutoff {
            return Err(error);
        }
        return Ok(TransitionReuseReport {
            reference: InstanceReport {
                initialization_cutoff: None,
                verdict: Verdict::Cutoff,
                stats: Stats {
                    work: meter.work(),
                    ..Stats::default()
                },
                constants: None,
                instances: InstanceStats {
                    structural_work: meter.work(),
                    ..InstanceStats::default()
                },
            },
            actions: Vec::new(),
            retained_keys: 0,
            retained_ordinals: 0,
        });
    }
    let SelectedQuery::Behavior { model, query } = selected.plan else {
        return Err(unsupported());
    };
    model
        .study_fixed_transition_reuse(&query, &meter)
        .map_err(|error| {
            let kind = if error == model_workbench_core::Diagnostic::WorkLimit {
                DiagnosticKind::Cutoff
            } else {
                crate::evaluation_kind(error)
            };
            Diagnostic::new(kind, format!("transition reuse analysis: {error:?}"))
        })?
        .ok_or_else(unsupported)
}

fn prefix_unsupported() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Unsupported,
        "the binding-prefix study requires a fixed state invariant without branch observation",
    )
}

fn unsupported() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Unsupported,
        "the dependency study requires a fixed state invariant with guarded updates and no branch observation",
    )
}
