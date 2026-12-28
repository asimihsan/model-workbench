//! Stream a typed v2 result for each declared query.

use std::{io::Write, path::PathBuf};

use model_workbench::{
    CheckOptions, Diagnostic, DiagnosticKind, QueryDescription, SolverMode, SolverVerdict,
    WorkUnits, check_with_verified_solver, describe,
};
use serde::Serialize;

use super::{Check, DiagnosticReport, Engine, RequestedOptions, check_status};
use crate::{
    exit::{Status, Tally},
    output_error, result_json,
};

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) solver: Option<SolverMode>,
    pub(crate) options: CheckOptions,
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
#[cfg_attr(test, schemars(extend("not" = serde_json::json!({"required": ["result", "diagnostic"]}))))]
struct Row<'a> {
    query: &'a QueryDescription,
    #[serde(flatten)]
    check: Check<'a>,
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
    let prepared = result_json::source(&request.model, Some(&mut source_sha256))
        .and_then(|doc| describe(&doc).map(|description| (doc, description)));
    let header = Header {
        schema: Schema::CheckAllV2,
        engine: Engine::current(),
        source_sha256: source_sha256.as_deref(),
        model: prepared.as_ref().ok().map(|(_, info)| info.model.as_str()),
        request: BatchRequest {
            work_limit_scope: WorkLimitScope::PerQuery,
            options: RequestedOptions::new(request.solver, &request.options),
        },
        diagnostic: prepared.as_ref().err().map(DiagnosticReport::from),
    };
    begin(&mut out, &header)?;

    let mut tally = Tally::default();
    let mut no_admissible = 0;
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
            match &result {
                Ok(report) => {
                    if let Some(status) = check_status(report) {
                        if status != Status::Cutoff {
                            tally.completed += 1;
                        }
                        tally.count(status);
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
            if index != 0 {
                out.write_all(b",").map_err(output_error)?;
            }
            serde_json::to_writer(
                &mut out,
                &Row {
                    query,
                    check: (&result).into(),
                },
            )
            .map_err(|error| output_error(error.into()))?;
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
    out.write_all(b"],\"totals\":").map_err(output_error)?;
    serde_json::to_writer(&mut out, &totals).map_err(|error| output_error(error.into()))?;
    writeln!(out, "}}").map_err(output_error)?;
    prepared.map(|_| tally.code())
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
