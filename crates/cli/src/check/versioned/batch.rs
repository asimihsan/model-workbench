//! Stream a typed v2 result for each declared query.

use std::{
    io::{self, Write},
    num::NonZeroUsize,
    path::PathBuf,
};

use model_workbench::{
    BatchCheckOptions, BatchCheckPlan, CheckOptions, Diagnostic, DiagnosticKind, QueryDescription,
    SolverCheckReport, SolverEvidence, SolverMode, SolverVerdict, WorkUnits,
};
use model_workbench_protocol::check::v2::{
    BatchFilters, BatchRequest, BatchSchema, BatchWriter, Header, QueryDescription as WireQuery,
    Row, Totals, WorkLimitScope,
};

use super::{
    artifact, check, check_status, diagnostic, engine, note_failed_expectation, requested, text,
};
use crate::{
    args,
    check::selection,
    exit::{Status, Tally},
    output_error, render, result_json,
};

mod ordered;
pub(crate) use ordered::MAX_JOBS;

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) json: bool,
    pub(crate) share_safety: bool,
    pub(crate) jobs: NonZeroUsize,
    pub(crate) solver: Option<SolverMode>,
    pub(crate) options: CheckOptions,
    pub(crate) trace_dir: Option<PathBuf>,
    pub(crate) filters: BatchFilters,
}

enum Output<W> {
    Json(BatchWriter<W>),
    Text(W),
}

type Checked = Result<SolverCheckReport, Diagnostic>;

fn visit(
    document: &model_workbench::Document,
    plan: &BatchCheckPlan,
    jobs: NonZeroUsize,
    mut emit: impl FnMut(&QueryDescription, Checked) -> Result<(), Diagnostic>,
) -> Result<(), Diagnostic> {
    let count = plan.selection().indices.len();
    if jobs.get() == 1
        || count < 2
        || (plan.options().share_safety && plan.proposed_group_len(0) == count)
    {
        for (query, result) in plan.sequential(document)? {
            emit(query, result)?;
        }
        return Ok(());
    }
    if plan.options().share_safety {
        let starts: Vec<_> = std::iter::successors(Some(0), |&start| {
            let next = start + plan.proposed_group_len(start);
            (next < count).then_some(next)
        })
        .collect();
        let starts = &starts;
        return ordered::visit(
            starts.len(),
            jobs,
            || {
                move |group| {
                    plan.sequential_group(document, starts[group])
                        .map(|rows| rows.collect::<Vec<_>>())
                }
            },
            |_, results| {
                for (query, result) in results? {
                    emit(query, result)?;
                }
                Ok(())
            },
        )
        .map_err(worker_error);
    }
    ordered::visit(
        count,
        jobs,
        || move |index| plan.check_independent(document, index),
        |index, result| {
            let query = plan.query(index).expect("scheduled batch position");
            emit(query, result)
        },
    )
    .map_err(worker_error)
}

fn worker_error(failure: ordered::Failure<Diagnostic>) -> Diagnostic {
    match failure {
        ordered::Failure::Start(error) => {
            args::input(format!("cannot start a batch worker: {error}"))
        }
        ordered::Failure::WorkerStopped => {
            args::input("a batch worker stopped before returning a result")
        }
        ordered::Failure::WorkerPanicked => args::input("a batch worker panicked"),
        ordered::Failure::Output(error) => error,
    }
}

pub(crate) fn run(out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut source_sha256 = None;
    let trace_dir = request.trace_dir.as_deref();
    let filtered = !request.filters.is_empty();
    let prepared = result_json::source(&request.model, Some(&mut source_sha256)).and_then(|doc| {
        let plan = BatchCheckPlan::prepare(
            &doc,
            request.filters,
            BatchCheckOptions {
                check: request.options.clone(),
                solver: request.solver,
                share_safety: request.share_safety,
                save_traces: trace_dir.is_some(),
            },
        )?;
        if let Some(directory) = trace_dir {
            std::fs::create_dir_all(directory).map_err(|error| {
                args::input(format!("cannot create {}: {error}", directory.display()))
            })?;
        }
        Ok((doc, plan))
    });
    let header = Header {
        schema: if filtered {
            BatchSchema::CheckSelectionV1
        } else {
            BatchSchema::CheckAllV2
        },
        engine: engine(),
        source_sha256: source_sha256.as_deref().map(Into::into),
        model: prepared.as_ref().ok().map(|(_, plan)| plan.model().into()),
        request: BatchRequest {
            work_limit_scope: WorkLimitScope::PerQuery,
            save_traces: prepared
                .as_ref()
                .map_or(trace_dir.is_some(), |(_, plan)| plan.options().save_traces),
            selection: prepared
                .as_ref()
                .ok()
                .and_then(|(_, plan)| plan.selection().selection.clone()),
            options: requested(request.solver, &request.options),
        },
        diagnostic: prepared.as_ref().err().map(diagnostic),
    };
    let mut output = if request.json {
        Output::Json(BatchWriter::begin(out, &header).map_err(output_error)?)
    } else {
        if let Err(error) = prepared.as_ref() {
            return Err(error.clone());
        }
        Output::Text(out)
    };

    let mut tally = Tally::default();
    let mut no_admissible = 0;
    let mut trace_errors = 0;
    let query_count = match &prepared {
        Ok((_, plan)) => Some(WorkUnits(plan.selection().indices.len() as u64)),
        Err(_) => None,
    };
    if let Ok((document, plan)) = &prepared {
        visit(document, plan, request.jobs, |query, result| {
            let trace = trace_dir.map(|directory| {
                artifact::batch_trace(directory, query, result.as_ref().ok(), &request.model)
            });
            let trace_failed = matches!(trace, Some(Err(_)));
            let legacy_trace_error = trace_failed
                && !request.json
                && request.solver.is_none()
                && matches!(
                    result.as_ref().map(|report| &report.evidence),
                    Ok(SolverEvidence::Exhaustive(_))
                );
            trace_errors += usize::from(trace_failed && !legacy_trace_error);
            match &result {
                Ok(report) => {
                    tally.expected += usize::from(report.expectation().is_some());
                    if let Some(status) = check_status(report) {
                        if status != Status::Cutoff {
                            tally.completed += 1;
                        }
                        if legacy_trace_error {
                            tally.errors += 1;
                        } else {
                            tally.count(status);
                        }
                    } else {
                        no_admissible += usize::from(
                            report.verdict() == SolverVerdict::NoAdmissibleConfiguration,
                        );
                        tally.errors += 1;
                        tally.completed += 1;
                    }
                }
                Err(error) => {
                    tally.check_diagnostics += 1;
                    if error.kind == DiagnosticKind::Cutoff {
                        tally.count(Status::Cutoff);
                    } else {
                        tally.errors += 1;
                    }
                }
            }
            match &mut output {
                Output::Json(batch) => batch
                    .write_row(&Row {
                        query: WireQuery {
                            scenario: query.scenario.as_str().into(),
                            property: query.property.as_str().into(),
                            kind: query.kind,
                            expectation: query.expectation.map(Into::into),
                        },
                        check: check(&result),
                        trace: trace.as_ref().map(artifact::publication),
                    })
                    .map_err(output_error)?,
                Output::Text(out) => render_text_row(
                    out,
                    query,
                    &result,
                    trace.as_ref().map(artifact::publication),
                    request.solver.is_some(),
                )
                .map_err(output_error)?,
            }
            match &mut output {
                Output::Json(batch) => batch.flush(),
                Output::Text(out) => out.flush(),
            }
            .map_err(output_error)
        })?;
    }
    let totals = Totals {
        queries: query_count,
        completed: WorkUnits(tally.completed as u64),
        passed: WorkUnits(tally.passed as u64),
        failed: WorkUnits(tally.failed as u64),
        cutoffs: WorkUnits(tally.cutoff as u64),
        diagnostics: WorkUnits(tally.check_diagnostics as u64),
        no_admissible_configuration: WorkUnits(no_admissible as u64),
    };
    match output {
        Output::Json(batch) => {
            let mut out = batch.finish(&totals).map_err(output_error)?;
            writeln!(out).map_err(output_error)?;
        }
        Output::Text(mut out) => {
            write!(
                out,
                "queries={} ok={} failed={} cutoff={} errors={} with_expect={}",
                query_count.map_or(0, |count| count.0),
                tally.passed,
                tally.failed,
                tally.cutoff,
                tally.errors,
                tally.expected,
            )
            .map_err(output_error)?;
            if trace_errors != 0 || request.solver.is_some() {
                write!(out, " trace_errors={trace_errors}").map_err(output_error)?;
            }
            writeln!(out).map_err(output_error)?;
            if let Ok((_, plan)) = &prepared {
                selection::write_summary(plan.selection(), &mut out).map_err(output_error)?;
            }
        }
    }
    prepared.map(|_| if trace_errors == 0 { tally.code() } else { 2 })
}

fn render_text_row(
    out: &mut impl Write,
    query: &QueryDescription,
    result: &Result<model_workbench::SolverCheckReport, Diagnostic>,
    trace: Option<artifact::Publication<'_>>,
    explicit: bool,
) -> io::Result<()> {
    let label = render::query(query);
    if !explicit {
        let publication_failed = matches!(trace, Some(artifact::Publication::Failed { .. }));
        if !publication_failed && let Ok(report) = result {
            note_failed_expectation(report);
        }
        match result {
            Ok(report) if let SolverEvidence::Exhaustive(exhaustive) = &report.evidence => {
                render::check_summary(out, &label, exhaustive, publication_failed)?;
                if let Some(artifact::Publication::Failed { diagnostic }) = trace {
                    let _ = writeln!(
                        io::stderr().lock(),
                        "error: {label}: {}",
                        diagnostic.message
                    );
                }
                return Ok(());
            }
            Err(error) if error.kind != DiagnosticKind::Cutoff => {
                let _ = writeln!(io::stderr().lock(), "error: {label}: {error}");
                return writeln!(out, "{:<10} {label}", "error");
            }
            _ => {}
        }
    }
    writeln!(out, "{label}")?;
    match result {
        Ok(report) => text::check(out, report, true)?,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            writeln!(out, "verdict=cutoff {error}")?;
        }
        Err(error) => writeln!(out, "diagnostic: {error}")?,
    }
    text::artifact(out, "trace", trace.as_ref())
}

#[cfg(test)]
mod schema;

#[cfg(test)]
mod interruption;
