//! Preserve ordinary Workbench accounting while sharing the fixed traversal.
use super::{CheckStart, apply_behavior_result, check_meter, finish_check, start_check};
use crate::elaborate::{Elaboration, SelectedQuery, Selection};
use crate::{
    CheckOptions, CheckReport, Diagnostic, Document, GenerationMode, QueryDescription, QueryKind,
    report,
};
use model_workbench_core::{Query, SharedInstanceRequest};

use crate::solver_check::{ExhaustiveNoInstance, SolverEvidence};

struct Prepared {
    index: usize,
    selection: Selection,
    report: CheckReport,
    setup_work: u64,
}

pub(crate) fn shared_declared_safety(
    document: &Document,
    queries: &[&QueryDescription],
    options: &CheckOptions,
    stats: &mut crate::SharingStats,
) -> Option<Vec<Result<SolverEvidence, Diagnostic>>> {
    let (first, rest) = queries.split_first()?;
    let scenario = &first.scenario;
    if rest.is_empty()
        || options.symmetry.is_some()
        || options.generation == GenerationMode::Projected
        || queries.iter().any(|query| {
            query.scenario != *scenario
                || !matches!(
                    query.kind,
                    QueryKind::Invariant | QueryKind::TransitionInvariant
                )
        })
    {
        return None;
    }
    let elaboration = Elaboration::read(document.tree.root()).ok()?;
    let mut rows = Vec::with_capacity(queries.len());
    let mut prepared = Vec::with_capacity(queries.len());
    for (index, query) in queries.iter().enumerate() {
        let selection = elaboration.select(scenario, &query.property, options.storage);
        let mut selection = match selection {
            Ok(selection) => selection,
            Err(error) => {
                rows.push(Some(Err(error)));
                continue;
            }
        };
        if !matches!(
            &selection.plan,
            SelectedQuery::Behavior {
                query: Query::Invariant(_) | Query::TransitionInvariant(_),
                ..
            }
        ) || selection.constants.iter().any(|(_, value)| value.is_none())
        {
            return None;
        }
        let selection_info = report::selection(&selection, scenario, &query.property);
        let meter = check_meter(options);
        match start_check(
            document,
            &mut selection,
            selection_info,
            options,
            false,
            &meter,
        ) {
            Ok(CheckStart::Ready(report)) => {
                rows.push(None);
                prepared.push(Prepared {
                    index,
                    selection,
                    report,
                    setup_work: meter.work(),
                });
            }
            Ok(CheckStart::Cutoff(report)) => {
                rows.push(Some(Ok(SolverEvidence::Exhaustive(Box::new(report)))))
            }
            Err(error) => rows.push(Some(Err(error))),
        }
    }
    if let Some(first) = prepared.first() {
        let SelectedQuery::Behavior { model, .. } = &first.selection.plan else {
            unreachable!("prepared safety check");
        };
        // Same source and scenario lower exactly the same template and
        // options before lowering each independent safety predicate.
        let requests: Vec<_> = prepared
            .iter()
            .map(|prepared| {
                let SelectedQuery::Behavior { query, .. } = &prepared.selection.plan else {
                    unreachable!("prepared safety check");
                };
                SharedInstanceRequest {
                    query,
                    limit: options.work_limit.unwrap_or(crate::DEFAULT_WORK_LIMIT),
                    setup_work: prepared.setup_work,
                }
            })
            .collect();
        let (results, traversal) = model.measure_shared_instances(&requests)?;
        stats.generated_edges += u128::from(traversal.named_edges);
        stats.query_edges += results
            .iter()
            .map(|row| u128::from(row.stats.named_edges))
            .sum::<u128>();
        for (mut prepared, result) in prepared.into_iter().zip(results) {
            let work = result.stats.work;
            let row = match apply_behavior_result(&prepared.selection, &mut prepared.report, result)
            {
                Ok((instances, constants)) => {
                    finish_check(
                        &prepared.selection,
                        &mut prepared.report,
                        instances,
                        constants,
                        work,
                    );
                    Ok(SolverEvidence::Exhaustive(Box::new(prepared.report)))
                }
                Err(error) if error.kind == crate::DiagnosticKind::NoInstance => Ok(
                    SolverEvidence::ExhaustiveNoInstance(Box::new(ExhaustiveNoInstance {
                        selection: prepared.report.selection,
                        expectation: prepared.report.expectation,
                    })),
                ),
                Err(error) => Err(error),
            };
            rows[prepared.index] = Some(row);
        }
    }
    Some(
        rows.into_iter()
            .map(|row| row.expect("completed batch row"))
            .collect(),
    )
}
