//! Stream checks for the declared queries in source order.

use std::{
    io::{self, Write},
    num::NonZeroUsize,
    path::PathBuf,
};

use model_workbench as workbench;
use model_workbench_protocol::check::v2::BatchFilters;

use super::{ordered, quality, selection, trace_output};

use crate::{
    args,
    exit::{Status, Tally, note_failure},
    output_error, render, result_json,
};

pub(crate) struct BatchRequest {
    pub(crate) model: PathBuf,
    pub(crate) options: workbench::CheckOptions,
    pub(crate) trace_dir: Option<PathBuf>,
    pub(crate) filters: BatchFilters,
    pub(crate) json: bool,
    pub(crate) verdict_words: bool,
    pub(crate) quality: bool,
    pub(crate) jobs: NonZeroUsize,
}

type Checked = (
    Result<workbench::CheckReport, workbench::Diagnostic>,
    Option<quality::Observation>,
);

pub(crate) fn run_batch(
    mut out: impl Write,
    request: BatchRequest,
) -> Result<u8, workbench::Diagnostic> {
    let BatchRequest {
        model,
        options,
        trace_dir,
        filters,
        json,
        verdict_words,
        quality,
        jobs,
    } = request;
    let model = model.as_path();
    let options = &options;
    let trace_dir = trace_dir.as_deref();
    let mut source_sha256 = None;
    let prepared =
        result_json::source(model, json.then_some(&mut source_sha256)).and_then(|document| {
            let description = workbench::describe(&document)?;
            let queries = workbench::select_batch_queries(&description.queries, filters)?;
            Ok((document, description, queries))
        });
    let (document, description, queries) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            if json {
                result_json::Batch::begin(
                    &mut out,
                    options,
                    source_sha256.as_deref(),
                    None,
                    trace_dir.is_some(),
                    Some(&error),
                )?
                .finish(&mut out, None, &Tally::default())?;
            }
            return Err(error);
        }
    };
    let setup = trace_dir.map_or(Ok(()), |directory| {
        std::fs::create_dir_all(directory)
            .map_err(|error| args::input(format!("cannot create {}: {error}", directory.display())))
    });
    let mut batch = json
        .then(|| {
            result_json::Batch::begin(
                &mut out,
                options,
                source_sha256.as_deref(),
                Some(&description.model),
                trace_dir.is_some(),
                setup.as_ref().err(),
            )
        })
        .transpose()?;
    let mut tally = Tally::default();
    if let Err(error) = setup {
        if let Some(mut batch) = batch {
            for &index in &queries.indices {
                let query = &description.queries[index];
                batch.row(&mut out, query, None, None, None)?;
            }
            tally.unstarted = queries.indices.len();
            batch.finish(&mut out, Some(queries.indices.len()), &tally)?;
        }
        return Err(error);
    }
    #[cfg(feature = "branch-coverage")]
    let mut passing_actions = if quality {
        let scenarios = queries
            .selection
            .as_ref()
            .map_or(&[][..], |selection| selection.filters.scenarios.as_slice());
        quality::PassingActions::new(
            queries
                .indices
                .iter()
                .map(|&index| &description.queries[index]),
            scenarios,
        )
    } else {
        quality::PassingActions::default()
    };
    let query_at = |position: usize| &description.queries[queries.indices[position]];
    let check = |position| {
        let query = query_at(position);
        if quality {
            quality::check(&document, query, options)
        } else {
            (
                workbench::check_with_options(&document, &query.scenario, &query.property, options),
                None,
            )
        }
    };
    let mut emit = |position, (checked, observation): Checked| {
        let query = query_at(position);
        let label = render::query(query);
        #[cfg(feature = "branch-coverage")]
        if let Some(observation) = &observation {
            passing_actions.observe(
                query,
                checked.as_ref().ok().map(|report| report.outcome),
                observation.actions(),
            );
        }
        match checked {
            Ok(report) => {
                let status = Status::of(&report);
                if report.outcome == workbench::Outcome::Cutoff {
                    tally.work_cutoffs += 1;
                } else {
                    tally.completed += 1;
                }
                tally.expected += usize::from(report.expectation.is_some());
                // Save the witness first, so a failed write is the query's line.
                let saved = trace_dir.map_or(Ok(None), |directory| {
                    let name = trace_output::batch_name(query);
                    trace_output::write(&directory.join(&name), Some(&report), true, [model]).map(
                        |receipt| {
                            receipt.map(|sha256| result_json::SavedTrace {
                                name,
                                sha256: json.then_some(sha256),
                            })
                        },
                    )
                });
                if let Some(batch) = &mut batch {
                    let trace = result_json::batch_trace(trace_dir.is_some(), &saved);
                    batch.row(
                        &mut out,
                        query,
                        Some(&report),
                        saved.as_ref().err(),
                        Some(trace),
                    )?;
                } else if verdict_words {
                    render::verdict_row(&mut out, &label, &report, saved.is_err())
                        .map_err(output_error)?;
                } else {
                    render::check_summary(&mut out, &label, &report, saved.is_err())
                        .map_err(output_error)?;
                }
                match saved {
                    Ok(_) => {
                        if status == Status::Failed && report.expectation.is_some() {
                            note_failure(&report);
                        }
                        tally.count(status);
                    }
                    Err(error) => {
                        let _ = writeln!(io::stderr().lock(), "error: {label}: {error}");
                        tally.errors += 1;
                    }
                }
            }
            Err(error) => {
                if let Some(directory) = trace_dir {
                    trace_output::note_existing(&trace_output::batch_path(directory, query));
                }
                if let Some(batch) = &mut batch {
                    batch.row(&mut out, query, None, Some(&error), None)?;
                } else if verdict_words {
                    writeln!(out, "diagnostic {label}").map_err(output_error)?;
                } else {
                    writeln!(out, "{:<10} {label}", "error").map_err(output_error)?;
                }
                let _ = writeln!(io::stderr().lock(), "error: {label}: {error}");
                tally.errors += 1;
                tally.check_diagnostics += 1;
            }
        }
        if let Some(observation) = observation {
            observation.render(&mut out, &label).map_err(output_error)?;
        }
        if quality {
            out.flush().map_err(output_error)?;
        }
        Ok::<_, workbench::Diagnostic>(())
    };
    let count = queries.indices.len();
    if jobs.get() == 1 || count < 2 {
        for position in 0..count {
            emit(position, check(position))?;
        }
    } else {
        ordered::visit(count, jobs, || check, emit).map_err(ordered::diagnostic)?;
    }
    #[cfg(feature = "branch-coverage")]
    passing_actions.render(&mut out).map_err(output_error)?;
    if let Some(batch) = batch {
        batch.finish(&mut out, Some(queries.indices.len()), &tally)?;
    } else if verdict_words {
        writeln!(
            out,
            "queries={} exit_ok={} exit_failed={} exit_cutoff={} exit_errors={} with_expect={}",
            queries.indices.len(),
            tally.passed,
            tally.failed,
            tally.cutoff,
            tally.errors,
            tally.expected
        )
        .map_err(output_error)?;
    } else {
        writeln!(
            out,
            "queries={} ok={} failed={} cutoff={} errors={} with_expect={}",
            queries.indices.len(),
            tally.passed,
            tally.failed,
            tally.cutoff,
            tally.errors,
            tally.expected
        )
        .map_err(output_error)?;
    }
    if !json {
        selection::write_summary(&queries, &mut out).map_err(output_error)?;
    }
    out.flush().map_err(output_error)?;
    Ok(tally.code())
}
