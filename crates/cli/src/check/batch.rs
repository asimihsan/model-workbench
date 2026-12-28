//! Stream checks for the declared queries in source order.

mod quality;

use std::{
    io::{self, Write},
    path::PathBuf,
};

use model_workbench as workbench;

use crate::{
    args,
    exit::{Status, Tally, note_failure},
    files, output_error, render, result_json,
};

pub(crate) struct BatchRequest {
    pub(crate) model: PathBuf,
    pub(crate) options: workbench::CheckOptions,
    pub(crate) trace_dir: Option<PathBuf>,
    pub(crate) json: bool,
    pub(crate) verdict_words: bool,
    pub(crate) quality: bool,
}

pub(crate) fn run_batch(
    mut out: impl Write,
    request: BatchRequest,
) -> Result<u8, workbench::Diagnostic> {
    let BatchRequest {
        model,
        options,
        trace_dir,
        json,
        verdict_words,
        quality,
    } = request;
    let model = model.as_path();
    let options = &options;
    let trace_dir = trace_dir.as_deref();
    let mut source_sha256 = None;
    let prepared =
        result_json::source(model, json.then_some(&mut source_sha256)).and_then(|document| {
            workbench::describe(&document).map(|description| (document, description))
        });
    let (document, description) = match prepared {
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
            for query in &description.queries {
                batch.row(&mut out, query, None, None, None)?;
            }
            tally.unstarted = description.queries.len();
            batch.finish(&mut out, Some(description.queries.len()), &tally)?;
        }
        return Err(error);
    }
    for query in &description.queries {
        let label = render::query(query);
        let (checked, observation) = if quality && query.kind == workbench::QueryKind::Temporal {
            let observed = workbench::check_with_trigger_coverage(
                &document,
                &query.scenario,
                &query.property,
                None,
                options,
            );
            let finding = observed.trigger_finding();
            (observed.result, Some((finding, observed.trigger_coverage)))
        } else {
            (
                workbench::check_with_options(&document, &query.scenario, &query.property, options),
                None,
            )
        };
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
                let saved = match (trace_dir, &report.witness) {
                    (Some(directory), Some(_)) => {
                        let name = format!("{}-{}.trace.json", query.scenario, query.property);
                        workbench::encode_trace(&report).and_then(|bytes| {
                            files::replace(&directory.join(&name), &bytes)?;
                            Ok(Some(result_json::SavedTrace {
                                name,
                                sha256: json.then(|| result_json::sha256(&bytes)),
                            }))
                        })
                    }
                    _ => Ok(None),
                };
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
                    let word = if saved.is_ok() {
                        status.word()
                    } else {
                        "error"
                    };
                    let expect = report
                        .expectation
                        .map_or("none", |e| render::verdict(e.outcome()));
                    writeln!(
                        out,
                        "{word:<10} {label} verdict={} expect={expect} work={} states={}",
                        render::verdict(report.outcome),
                        report.stats.work,
                        report.stats.states
                    )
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
        if let Some((finding, coverage)) = observation {
            quality::render(&mut out, &label, finding, &coverage).map_err(output_error)?;
        }
    }
    if let Some(batch) = batch {
        batch.finish(&mut out, Some(description.queries.len()), &tally)?;
    } else if verdict_words {
        writeln!(
            out,
            "queries={} exit_ok={} exit_failed={} exit_cutoff={} exit_errors={} with_expect={}",
            description.queries.len(),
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
            description.queries.len(),
            tally.passed,
            tally.failed,
            tally.cutoff,
            tally.errors,
            tally.expected
        )
        .map_err(output_error)?;
    }
    Ok(tally.code())
}
