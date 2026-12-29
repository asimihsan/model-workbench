//! Reuse one admitted projected traversal for compatible fixed queries.

use model_workbench_core::{Query, SharedProjectedTraversal, StorageMode};

use crate::elaborate::{Elaboration, SelectedQuery};
use crate::{Diagnostic, Document};

use super::{ReducedSafetyCheck, counterexample::finish_check};

#[derive(Debug)]
pub struct SharedReducedSafetyBatch {
    pub rows: Vec<Result<ReducedSafetyCheck, Diagnostic>>,
    pub traversals: Vec<SharedProjectedTraversal>,
}

/// Try sharing projection-only state safety checks of the same fixed scenario.
/// A declined group can be checked independently via the normal reduction API.
/// Each produced row retains separate planning, work and replay evidence.
pub fn try_check_shared_reduced_safety(
    document: &Document,
    scenario: &str,
    properties: &[&str],
    work_limit: u64,
    include_trace: bool,
) -> Option<SharedReducedSafetyBatch> {
    try_check_shared_reduced_safety_with_analysis_limit(
        document,
        scenario,
        properties,
        work_limit,
        include_trace,
        None,
    )
}

/// Apply the same dependency ceiling separately to all selected queries.
pub fn try_check_shared_reduced_safety_with_analysis_limit(
    document: &Document,
    scenario: &str,
    properties: &[&str],
    work_limit: u64,
    include_trace: bool,
    analysis_work_limit: Option<u64>,
) -> Option<SharedReducedSafetyBatch> {
    let elaborated = Elaboration::read(document.tree.root()).ok()?;
    let selected = properties
        .iter()
        .map(|property| elaborated.select(scenario, property, StorageMode::Auto))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let SelectedQuery::Behavior { model, .. } = &selected.first()?.plan else {
        return None;
    };
    let queries = selected
        .iter()
        .map(|selected| match &selected.plan {
            SelectedQuery::Behavior {
                query: query @ Query::Invariant(_),
                ..
            } if selected.constants.iter().all(|(_, value)| value.is_some()) => {
                Some((query, work_limit))
            }
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    // Lowering the identical source and fixed scenario gives each query the
    // same template. Core admits shared traversal only for equal certified keys.
    let batch = match analysis_work_limit {
        Some(cap) => model.study_shared_projected_safety_with_analysis_limit(&queries, cap),
        None => model.study_shared_projected_safety(&queries),
    };
    Some(SharedReducedSafetyBatch {
        rows: properties
            .iter()
            .zip(&selected)
            .zip(batch.results)
            .map(|((&property, selection), report)| {
                finish_check(
                    document,
                    scenario,
                    property,
                    selection,
                    report,
                    include_trace,
                )
            })
            .collect(),
        traversals: batch.traversals,
    })
}
