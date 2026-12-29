//! Matched experimental searches over the complete bindings of one scenario.
use model_workbench_core::{
    Query, SharedSafetyResult, SharedTraversal, Stats, StorageMode, Verdict,
};

use crate::elaborate::{Elaboration, SelectedQuery, Selection};
use crate::{Diagnostic, DiagnosticKind, Document, Outcome, Witness, report};

#[derive(Debug)]
pub struct FixedSafetyBatch {
    pub rows: Vec<Result<FixedSafetyCheck, Diagnostic>>,
    pub traversal: Option<SharedTraversal>,
}

#[derive(Debug)]
pub struct FixedSafetyCheck {
    pub outcome: Result<Outcome, Diagnostic>,
    pub stats: Stats,
    pub witness: Option<Witness>,
}

/// Check the fixed safety properties of one exact scenario. Both study arms
/// charge work at the fixed-model Core entry point. The ordinary check API
/// includes configuration generation under its own accounting contract.
pub fn study_fixed_safety(
    document: &Document,
    scenario: &str,
    requests: &[(&str, u64)],
    share: bool,
) -> Result<FixedSafetyBatch, Diagnostic> {
    let elaboration = Elaboration::read(document.tree.root())?;
    let mut rows = Vec::with_capacity(requests.len());
    let mut selected = Vec::with_capacity(requests.len());

    for (index, &(property, limit)) in requests.iter().enumerate() {
        let selection = elaboration.select(scenario, property, StorageMode::Auto);
        match selection {
            Ok(selection)
                if matches!(
                    &selection.plan,
                    SelectedQuery::Behavior {
                        query: Query::Invariant(_) | Query::TransitionInvariant(_),
                        ..
                    }
                ) && selection.constants.iter().all(|(_, value)| value.is_some()) =>
            {
                rows.push(Ok(None));
                selected.push((index, selection, limit));
            }
            Ok(_) => rows.push(Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "the safety search study requires a declared invariant and fixed scenario bindings",
            ))),
            Err(error) => rows.push(Err(error)),
        }
    }
    let traversal = if let Some((_, first, _)) = selected.first() {
        let SelectedQuery::Behavior { model, .. } = &first.plan else {
            unreachable!("selected safety check");
        };
        // Every selection lowers the identical scenario's facts, initializer
        // and actions before lowering its property. Layout and execution
        // policy match because both arms use the same storage and defaults.
        let queries: Vec<_> = selected
            .iter()
            .map(|(_, selection, limit)| {
                let SelectedQuery::Behavior { query, .. } = &selection.plan else {
                    unreachable!("selected safety check");
                };
                (query, *limit)
            })
            .collect();
        let (results, traversal) = model
            .study_fixed_safety(&queries, share)
            .expect("selected fixed safety checks");
        for ((index, selection, _), result) in selected.into_iter().zip(results) {
            rows[index] = Ok(Some(convert(&selection, result)));
        }
        traversal
    } else {
        None
    };
    Ok(FixedSafetyBatch {
        rows: rows
            .into_iter()
            .map(|row| row.map(|check| check.expect("checked row")))
            .collect(),
        traversal,
    })
}

fn convert(selection: &Selection, result: SharedSafetyResult) -> FixedSafetyCheck {
    let stats = result.stats;
    let mut witness = None;
    let outcome = match result.verdict {
        Verdict::Holds => Ok(Outcome::Holds),
        Verdict::Cutoff => Ok(Outcome::Cutoff),
        Verdict::Violation(path) => {
            witness = Some(report::witness(selection, path));
            Ok(Outcome::Violation)
        }
        Verdict::NoInstance => Err(super::no_instance()),
        Verdict::NoInitialState => Err(Diagnostic::new(
            DiagnosticKind::NoInitialState,
            "no initial state",
        )),
        Verdict::Invalid(error) => Err(super::invalid(error)),
        Verdict::EvaluationError(error) => Err(super::evaluation(error, stats.work)),
        Verdict::TransitionPredicateError(error) => {
            let mut diagnostic = super::evaluation(error, stats.work);
            diagnostic.span = selection.transition_span.clone();
            Err(diagnostic)
        }
        Verdict::Found(_) | Verdict::Unreachable => unreachable!("selected safety check"),
    };
    FixedSafetyCheck {
        outcome,
        stats,
        witness,
    }
}

#[cfg(feature = "behavioral-reduction-study")]
#[derive(Debug)]
pub struct FixedProjectedSafetyBatch {
    pub rows: Vec<Result<model_workbench_core::ProjectionReport, Diagnostic>>,
    pub traversals: Vec<model_workbench_core::SharedProjectedTraversal>,
}

/// Compare isolated and shared dependency projection for a single exact
/// scenario. Every query retains its own work limit and replay result.
#[cfg(feature = "behavioral-reduction-study")]
pub fn study_fixed_projected_safety_batch(
    document: &Document,
    scenario: &str,
    requests: &[(&str, u64)],
    share: bool,
) -> Result<FixedProjectedSafetyBatch, Diagnostic> {
    let elaboration = Elaboration::read(document.tree.root())?;
    let mut rows = Vec::with_capacity(requests.len());
    let mut selected = Vec::with_capacity(requests.len());
    for (index, &(property, limit)) in requests.iter().enumerate() {
        match elaboration.select(scenario, property, StorageMode::Auto) {
            Ok(selection) if selection.constants.iter().all(|(_, value)| value.is_some()) => {
                if let SelectedQuery::Behavior {
                    model,
                    query: query @ Query::Invariant(_),
                } = selection.plan
                {
                    selected.push((index, model, query, limit));
                    rows.push(None);
                    continue;
                }
                rows.push(Some(Err(projected_batch_unsupported())));
            }
            Ok(_) => rows.push(Some(Err(projected_batch_unsupported()))),
            Err(error) => rows.push(Some(Err(error))),
        }
    }
    let mut traversals = Vec::new();
    if share {
        if let Some((_, first, _, _)) = selected.first() {
            let queries: Vec<_> = selected
                .iter()
                .map(|(_, _, query, limit)| (query, *limit))
                .collect();
            // The shared model comes from the same source and fixed scenario.
            // Workbench lowers the identical template before lowering each property.
            let batch = first.study_shared_projected_safety(&queries);
            for ((index, _, _, _), report) in selected.iter().zip(batch.results) {
                rows[*index] = Some(Ok(report));
            }
            traversals = batch.traversals;
            for traversal in &mut traversals {
                for index in &mut traversal.requests {
                    *index = selected[*index].0;
                }
            }
        }
    } else {
        for (index, model, query, limit) in selected {
            rows[index] = Some(Ok(model.study_fixed_safety_projection(&query, limit)));
        }
    }
    Ok(FixedProjectedSafetyBatch {
        rows: rows
            .into_iter()
            .map(|row| row.expect("completed projected safety row"))
            .collect(),
        traversals,
    })
}

#[cfg(feature = "behavioral-reduction-study")]
fn projected_batch_unsupported() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Unsupported,
        "the projected safety batch requires declared state invariants and fixed scenario bindings",
    )
}
