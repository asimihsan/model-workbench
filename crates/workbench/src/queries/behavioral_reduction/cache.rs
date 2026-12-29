use model_workbench_core::{
    EmptyGroupCacheLimits, Meter, ProjectedDeltaCacheReport, StorageMode, TransitionCacheExecution,
    TransitionCacheKind,
};

use super::{payload_lifting_cutoff, unsupported};
use crate::elaborate::{SelectedQuery, elaborate_with_storage};
use crate::{Diagnostic, DiagnosticKind, Document};

/// Compare empty-group caching on the same dependency projection.
pub fn study_fixed_safety_projection_empty_cache(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<model_workbench_core::ProjectedEmptyCacheReport, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    match selected.plan {
        SelectedQuery::Behavior { model, query } => {
            Ok(model.study_fixed_safety_projection_empty_cache(&query, work_limit))
        }
        _ => Err(unsupported()),
    }
}

/// Compare complete empty-group caching with the same certified class traversal.
pub fn study_fixed_projected_payload_empty_cache(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
) -> Result<model_workbench_core::ProjectedEmptyCacheReport, Diagnostic> {
    study_fixed_projected_payload_empty_cache_with_limits(
        document,
        scenario,
        property,
        groups,
        work_limit,
        EmptyGroupCacheLimits::default(),
    )
}

/// Compare bounded retention profiles on the same certified class traversal.
pub fn study_fixed_projected_payload_empty_cache_with_limits(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
    limits: EmptyGroupCacheLimits,
) -> Result<model_workbench_core::ProjectedEmptyCacheReport, Diagnostic> {
    class_empty_cache(
        document, scenario, property, groups, work_limit, limits, false,
    )
}

/// Measure empty-group reuse after ordered binding generation and indexing.
pub fn study_fixed_projected_payload_indexed_empty_cache(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
    limits: EmptyGroupCacheLimits,
) -> Result<model_workbench_core::ProjectedEmptyCacheReport, Diagnostic> {
    class_empty_cache(
        document, scenario, property, groups, work_limit, limits, true,
    )
}

fn class_empty_cache(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
    limits: EmptyGroupCacheLimits,
    indexed: bool,
) -> Result<model_workbench_core::ProjectedEmptyCacheReport, Diagnostic> {
    use model_workbench_core::ProjectedEmptyCacheReport;

    let meter = model_workbench_core::Meter::new(Some(work_limit));
    match crate::elaborate::with_payload_classes(
        document.tree.root(),
        scenario,
        property,
        groups,
        &meter,
        |model, query, partitions, lifts, meter| {
            if indexed {
                model.study_fixed_projected_ordered_class_indexed_empty_cache(
                    query, partitions, lifts, meter, limits,
                )
            } else {
                model.study_fixed_projected_ordered_class_empty_cache_with_limits(
                    query, partitions, lifts, meter, limits,
                )
            }
        },
    ) {
        Err(error) if error.kind == DiagnosticKind::Cutoff => Ok(ProjectedEmptyCacheReport {
            reference: {
                let mut report = payload_lifting_cutoff(&meter);
                report.cache_execution = Some(TransitionCacheExecution::not_planned(
                    TransitionCacheKind::EmptyGroups,
                ));
                if indexed {
                    report.binding_counts = Some(Default::default());
                }
                report
            },
            cache: None,
        }),
        result => result,
    }
}

/// Replay bounded write deltas on the certified dependency projection.
pub fn study_fixed_safety_projection_delta_cache(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<ProjectedDeltaCacheReport, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, StorageMode::Auto)?;
    match selected.plan {
        SelectedQuery::Behavior { model, query } => {
            Ok(model.study_fixed_safety_projection_delta_cache(&query, work_limit))
        }
        _ => Err(unsupported()),
    }
}

/// Replay bounded write deltas in the certified class traversal.
pub fn study_fixed_projected_payload_delta_cache(
    document: &Document,
    scenario: &str,
    property: &str,
    groups: &[(&str, &[&str])],
    work_limit: u64,
) -> Result<ProjectedDeltaCacheReport, Diagnostic> {
    let meter = Meter::new(Some(work_limit));
    match crate::elaborate::with_payload_classes(
        document.tree.root(),
        scenario,
        property,
        groups,
        &meter,
        |model, query, partitions, lifts, meter| {
            model.study_fixed_projected_ordered_class_delta_cache(query, partitions, lifts, meter)
        },
    ) {
        Err(error) if error.kind == DiagnosticKind::Cutoff => Ok(ProjectedDeltaCacheReport {
            reference: {
                let mut report = payload_lifting_cutoff(&meter);
                report.cache_execution = Some(TransitionCacheExecution::not_planned(
                    TransitionCacheKind::Deltas,
                ));
                report
            },
            cache: None,
        }),
        result => result,
    }
}
