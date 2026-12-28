//! Stream a typed v2 result for each declared query.

use std::{
    io::{self, Write},
    path::PathBuf,
};

use model_workbench::{
    CheckOptions, Diagnostic, DiagnosticKind, QueryDescription, SolverEvidence, SolverMode,
    SolverVerdict, WorkUnits, check_with_verified_solver, describe,
};
use serde::Serialize;

use super::{
    Check, DiagnosticReport, Engine, RequestedOptions, artifact, check_status,
    note_failed_expectation, text,
};
use crate::{
    args,
    exit::{Status, Tally},
    output_error, render, result_json,
};

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) json: bool,
    pub(crate) solver: Option<SolverMode>,
    pub(crate) options: CheckOptions,
    pub(crate) trace_dir: Option<PathBuf>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
enum Schema {
    #[serde(rename = "model-workbench/check-all/v2")]
    CheckAllV2,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
enum WorkLimitScope {
    #[serde(rename = "per_query")]
    PerQuery,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct BatchRequest<'a> {
    work_limit_scope: WorkLimitScope,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    save_traces: bool,
    #[serde(flatten)]
    options: RequestedOptions<'a>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct Header<'a> {
    schema: Schema,
    engine: Engine,
    source_sha256: Option<&'a str>,
    model: Option<&'a str>,
    request: BatchRequest<'a>,
    diagnostic: Option<DiagnosticReport<'a>>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(extend(
    "not" = serde_json::json!({"required": ["result", "diagnostic"]}),
    "allOf" = [artifact::trace_requires_witness()]
)))]
struct Row<'a> {
    query: &'a QueryDescription,
    #[serde(flatten)]
    check: Check<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trace: Option<artifact::Publication<'a>>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct Totals {
    queries: Option<WorkUnits>,
    completed: WorkUnits,
    passed: WorkUnits,
    failed: WorkUnits,
    cutoffs: WorkUnits,
    diagnostics: WorkUnits,
    no_admissible_configuration: WorkUnits,
}

pub(crate) fn run(mut out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut source_sha256 = None;
    let trace_dir = request.trace_dir.as_deref();
    let prepared = result_json::source(&request.model, Some(&mut source_sha256)).and_then(|doc| {
        let description = describe(&doc)?;
        if let Some(directory) = trace_dir {
            std::fs::create_dir_all(directory).map_err(|error| {
                args::input(format!("cannot create {}: {error}", directory.display()))
            })?;
        }
        Ok((doc, description))
    });
    let header = Header {
        schema: Schema::CheckAllV2,
        engine: Engine::current(),
        source_sha256: source_sha256.as_deref(),
        model: prepared.as_ref().ok().map(|(_, info)| info.model.as_str()),
        request: BatchRequest {
            work_limit_scope: WorkLimitScope::PerQuery,
            save_traces: trace_dir.is_some(),
            options: RequestedOptions::new(request.solver, &request.options),
        },
        diagnostic: prepared.as_ref().err().map(DiagnosticReport::from),
    };
    if request.json {
        begin(&mut out, &header)?;
    } else if let Err(error) = prepared.as_ref() {
        return Err(error.clone());
    }

    let mut tally = Tally::default();
    let mut no_admissible = 0;
    let mut trace_errors = 0;
    let query_count = match &prepared {
        Ok((_, info)) => Some(WorkUnits(info.queries.len() as u64)),
        Err(_) => None,
    };
    if let Ok((document, info)) = &prepared {
        for (index, query) in info.queries.iter().enumerate() {
            let result = check_with_verified_solver(
                document,
                &query.scenario,
                &query.property,
                &request.options,
                request.solver,
            );
            let trace = trace_dir
                .map(|directory| artifact::batch_trace(directory, query, result.as_ref().ok()));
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
            if request.json {
                if index != 0 {
                    out.write_all(b",").map_err(output_error)?;
                }
                serde_json::to_writer(
                    &mut out,
                    &Row {
                        query,
                        check: (&result).into(),
                        trace: trace.as_ref().map(artifact::Publication::from),
                    },
                )
                .map_err(|error| output_error(error.into()))?;
            } else {
                render_text_row(
                    &mut out,
                    query,
                    &result,
                    trace.as_ref().map(artifact::Publication::from),
                    request.solver.is_some(),
                )
                .map_err(output_error)?;
            }
        }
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
    if request.json {
        out.write_all(b"],\"totals\":").map_err(output_error)?;
        serde_json::to_writer(&mut out, &totals).map_err(|error| output_error(error.into()))?;
        writeln!(out, "}}").map_err(output_error)?;
    } else {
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

fn begin(out: &mut impl Write, header: &Header<'_>) -> Result<(), Diagnostic> {
    let bytes = serde_json::to_vec(header).map_err(|error| output_error(error.into()))?;
    let prefix = bytes
        .strip_suffix(b"}")
        .expect("a header serializes to an object");
    out.write_all(prefix).map_err(output_error)?;
    out.write_all(b",\"rows\":[").map_err(output_error)
}

#[cfg(test)]
mod schema;
