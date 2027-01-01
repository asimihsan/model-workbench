//! Execute explicit reduced batch checks in declared order.

use std::{io::Write, num::NonZeroUsize, ops::Range, path::PathBuf};

use model_workbench::{
    BatchCheckOptions, BatchCheckPlan, CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic,
    DiagnosticKind, Document, QueryDescription, ReducedCheckOptions, ReducedSafetyCheck, WorkUnits,
    check_reduced_safety_with_options,
};
use model_workbench_protocol::{
    check::v2::{
        ArtifactPublication, BatchFilters, QueryDescription as WireQuery, Totals, WorkLimitScope,
    },
    reduced_safety::{AtomClass, BindingStrategy, Check, EmptyCacheLimits},
    reduced_safety_batch as wire,
};

use crate::{
    args,
    check::{ordered, selection},
    output_error, result_json,
};

use super::{
    Checked, DisplayQuery, core_binding_strategy, core_empty_cache, text, trace_output, versioned,
    with_class_refs,
};

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) output: crate::check::Output,
    pub(crate) filters: BatchFilters,
    pub(crate) classes: Vec<(String, Vec<String>)>,
    pub(crate) work_limit: Option<u64>,
    pub(crate) analysis_work_limit: Option<u64>,
    pub(crate) binding_strategy: Option<BindingStrategy>,
    pub(crate) empty_cache_limits: Option<EmptyCacheLimits>,
    pub(crate) share_safety: bool,
    pub(crate) jobs: NonZeroUsize,
    pub(crate) trace_dir: Option<PathBuf>,
}

enum Output<W> {
    Json(wire::BatchWriter<W>),
    Text(W),
}

pub(crate) fn run(out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let trace_dir = request.trace_dir.as_deref();
    let mut digest = None;
    let prepared = result_json::source(&request.model, Some(&mut digest)).and_then(|document| {
        let plan = BatchCheckPlan::prepare(
            &document,
            request.filters,
            BatchCheckOptions {
                check: CheckOptions {
                    work_limit: Some(limit),
                    ..Default::default()
                },
                share_safety: request.share_safety,
                save_traces: trace_dir.is_some(),
                ..Default::default()
            },
        )?;
        if let Some(directory) = trace_dir {
            std::fs::create_dir_all(directory).map_err(|error| {
                args::input(format!("cannot create {}: {error}", directory.display()))
            })?;
        }
        Ok((document, plan))
    });
    let header = wire::Header {
        schema: wire::Schema::V1,
        engine: versioned::engine(),
        source_sha256: digest.as_deref().map(Into::into),
        model: prepared.as_ref().ok().map(|(_, plan)| plan.model().into()),
        request: wire::Request {
            work_limit_scope: WorkLimitScope::PerQuery,
            work_limit: WorkUnits(limit),
            analysis_work_limit: request.analysis_work_limit.map(WorkUnits),
            binding_strategy: request.binding_strategy,
            empty_cache_limits: request.empty_cache_limits,
            classes: request
                .classes
                .iter()
                .map(|(sort, members)| AtomClass {
                    sort: sort.as_str().into(),
                    members: members
                        .iter()
                        .map(|member| member.as_str().into())
                        .collect(),
                })
                .collect(),
            share_safety: request.share_safety,
            save_traces: trace_dir.is_some(),
            selection: prepared
                .as_ref()
                .ok()
                .and_then(|(_, plan)| plan.selection().selection.clone()),
        },
        diagnostic: prepared.as_ref().err().map(versioned::diagnostic),
    };
    let mut output = if request.output.is_json() {
        Output::Json(wire::BatchWriter::begin(out, &header).map_err(output_error)?)
    } else {
        if let Err(error) = &prepared {
            return Err(error.clone());
        }
        Output::Text(out)
    };

    let mut totals = Totals::default();
    let mut fatal = false;
    if let Ok((document, plan)) = &prepared {
        totals.queries = Some(WorkUnits(plan.selection().indices.len() as u64));
        with_class_refs(&request.classes, |groups| {
            visit(
                document,
                plan,
                groups,
                ReducedCheckOptions {
                    work_limit: limit,
                    analysis_work_limit: request.analysis_work_limit,
                    include_trace: trace_dir.is_some(),
                    bindings: core_binding_strategy(request.binding_strategy),
                    empty_cache: request.empty_cache_limits.map(core_empty_cache),
                },
                request.jobs,
                |query, checked| {
                    let receipt = trace_dir.map(|directory| {
                        let path = trace_output::batch_path(directory, query);
                        match checked.as_ref().ok().and_then(|row| row.trace.as_ref()) {
                            Some(Ok(bytes)) => {
                                trace_output::publish(&path, bytes, true, [request.model.as_path()])
                                    .map(Some)
                            }
                            Some(Err(error)) => Err(error.clone()),
                            None => {
                                trace_output::note_existing(&path);
                                Ok(None)
                            }
                        }
                    });
                    let row = wire::Row {
                        query: WireQuery {
                            scenario: query.scenario.as_str().into(),
                            property: query.property.as_str().into(),
                            kind: query.kind,
                            expectation: query.expectation.map(Into::into),
                        },
                        check: match &checked {
                            Ok(checked) => Check::Checked {
                                result: checked.evidence.clone(),
                            },
                            Err(error) => Check::Error {
                                diagnostic: versioned::diagnostic(error),
                            },
                        },
                        binding_execution: checked
                            .as_ref()
                            .ok()
                            .and_then(|check| check.binding_execution),
                        empty_cache_execution: checked
                            .as_ref()
                            .ok()
                            .and_then(|check| check.empty_cache_execution),
                        trace: receipt.as_ref().map(versioned::artifact::publication),
                    };
                    fatal |= checked
                        .as_ref()
                        .is_err_and(|error| error.kind != DiagnosticKind::Cutoff)
                        || matches!(receipt, Some(Err(_)));
                    row.record(&mut totals);
                    match &mut output {
                        Output::Json(batch) => {
                            batch.write_row(&row).map_err(output_error)?;
                            batch.flush().map_err(output_error)?;
                        }
                        Output::Text(out) => {
                            match &checked {
                                Ok(checked) => text(
                                    out,
                                    &DisplayQuery {
                                        scenario: &query.scenario,
                                        property: &query.property,
                                        limit,
                                        symmetry: !groups.is_empty(),
                                        binding_strategy: request.binding_strategy,
                                    },
                                    checked,
                                )
                                .map_err(output_error)?,
                                Err(error) => writeln!(
                                    out,
                                    "{} in {}: {error}",
                                    query.property, query.scenario
                                )
                                .map_err(output_error)?,
                            }
                            render_trace(out, row.trace.as_ref()).map_err(output_error)?;
                            out.flush().map_err(output_error)?;
                        }
                    }
                    Ok(())
                },
            )
        })?;
    }
    let mut out = match output {
        Output::Json(batch) => {
            let mut out = batch.finish(&totals).map_err(output_error)?;
            writeln!(out).map_err(output_error)?;
            out
        }
        Output::Text(mut out) => {
            writeln!(
                out,
                "queries={} ok={} failed={} cutoff={} diagnostics={}",
                totals.queries.map_or(0, |count| count.0),
                totals.passed.0,
                totals.failed.0,
                totals.cutoffs.0,
                totals.diagnostics.0,
            )
            .map_err(output_error)?;
            if let Ok((_, plan)) = &prepared {
                selection::write_summary(plan.selection(), &mut out).map_err(output_error)?;
            }
            out
        }
    };
    out.flush().map_err(output_error)?;
    prepared.map(|_| {
        if fatal {
            2
        } else if totals.failed.0 > 0 {
            1
        } else if totals.cutoffs.0 > 0 {
            3
        } else {
            0
        }
    })
}

fn render_trace(
    out: &mut impl Write,
    receipt: Option<&ArtifactPublication<'_>>,
) -> std::io::Result<()> {
    match receipt {
        Some(ArtifactPublication::Saved { sha256 }) => writeln!(out, "trace: saved ({sha256})"),
        Some(ArtifactPublication::Failed { diagnostic }) => {
            writeln!(out, "trace: {}", diagnostic.message)
        }
        _ => Ok(()),
    }
}

type SearchResult = Result<ReducedSafetyCheck, Diagnostic>;

fn visit(
    document: &Document,
    plan: &BatchCheckPlan,
    groups: &[(&str, &[&str])],
    options: ReducedCheckOptions,
    jobs: NonZeroUsize,
    mut emit: impl FnMut(&QueryDescription, Result<Checked, Diagnostic>) -> Result<(), Diagnostic>,
) -> Result<(), Diagnostic> {
    let count = plan.selection().indices.len();
    let query_at = |position| plan.query(position).expect("selected reduced batch query");
    let check = |query: &QueryDescription| {
        check_reduced_safety_with_options(
            document,
            &query.scenario,
            &query.property,
            groups,
            options,
        )
    };
    let results = |positions: Range<usize>| {
        let mut pending = Vec::new().into_iter();
        let end = positions.end;
        positions.map(move |position| {
            let query = query_at(position);
            let result = pending
                .next()
                .or_else(|| {
                    pending = shared(document, plan, position..end, options)?.into_iter();
                    pending.next()
                })
                .unwrap_or_else(|| check(query));
            (query, result.and_then(Checked::try_from))
        })
    };
    if jobs.get() == 1
        || count < 2
        || (plan.options().share_safety && plan.proposed_group_len(0) == count)
    {
        for (query, result) in results(0..count) {
            emit(query, result)?;
        }
        return Ok(());
    }
    if plan.options().share_safety {
        let groups: Vec<_> = ordered::candidate_groups(plan).collect();
        return ordered::visit_stoppable(
            groups.len(),
            jobs,
            || {
                |group: usize, stop: &std::sync::atomic::AtomicBool| {
                    ordered::collect_until_stopped(results(groups[group].clone()), stop)
                }
            },
            |_, rows| {
                for (query, result) in rows {
                    emit(query, result)?;
                }
                Ok(())
            },
        )
        .map_err(ordered::diagnostic);
    }

    ordered::visit(
        count,
        jobs,
        || |position| check(query_at(position)).and_then(Checked::try_from),
        |position, result| emit(query_at(position), result),
    )
    .map_err(ordered::diagnostic)
}

#[cfg(feature = "shared-safety-study")]
fn shared(
    document: &Document,
    plan: &BatchCheckPlan,
    positions: Range<usize>,
    options: ReducedCheckOptions,
) -> Option<Vec<SearchResult>> {
    use model_workbench::QueryKind;

    let position = positions.start;
    let count = plan.proposed_group_len(position).min(positions.len());
    if count < 2 {
        return None;
    }
    let query = plan.query(position)?;
    let members = (position..position + count)
        .map(|index| {
            plan.query(index)
                .expect("selected reduced sharing candidate")
        })
        .take_while(|query| query.kind == QueryKind::Invariant)
        .map(|query| query.property.as_str())
        .collect::<Vec<_>>();
    if members.len() < 2 {
        return None;
    }
    model_workbench::try_check_shared_reduced_safety_with_analysis_limit(
        document,
        &query.scenario,
        &members,
        options.work_limit,
        options.include_trace,
        options.analysis_work_limit,
    )
    .map(|batch| batch.rows)
}

#[cfg(not(feature = "shared-safety-study"))]
fn shared(
    _: &Document,
    _: &BatchCheckPlan,
    _: Range<usize>,
    _: ReducedCheckOptions,
) -> Option<Vec<SearchResult>> {
    None
}

#[cfg(all(test, feature = "shared-safety-study"))]
mod tests {
    use super::*;

    #[test]
    fn sharing_cannot_expand_past_a_worker_range() {
        let document = model_workbench::prepare(
            "model M {
                var started: Bool
                init { not started }
                action start() when not started { started := true }
                invariant One = started or not started
                invariant Two = started == started
                invariant Three = started implies started
                scenario S {}
                check One in S expect holds
                check Two in S expect holds
                check Three in S expect holds
            }",
        )
        .unwrap();
        let plan = BatchCheckPlan::prepare(
            &document,
            BatchFilters::default(),
            BatchCheckOptions {
                share_safety: true,
                ..Default::default()
            },
        )
        .unwrap();
        let options = ReducedCheckOptions {
            work_limit: 10_000,
            analysis_work_limit: None,
            include_trace: false,
            bindings: core_binding_strategy(None),
            empty_cache: None,
        };
        assert_eq!(plan.proposed_group_len(0), 3);
        assert_eq!(shared(&document, &plan, 0..2, options).unwrap().len(), 2);
        assert!(shared(&document, &plan, 0..1, options).is_none());
    }
}
