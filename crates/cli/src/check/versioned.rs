//! Versioned output for declared single checks.

use std::{io::Write, path::PathBuf};

use model_workbench::{
    CanonicalRows, CheckOptions, CheckResultV2, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind,
    ExecutionMode, GenerationMode, SolverCheckReport, SolverMode, SolverVerdict, WorkUnits,
    check_with_verified_solver,
};
use serde::Serialize;

use crate::{exit::Status, output_error, result_json};

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) scenario: String,
    pub(crate) property: String,
    pub(crate) solver: Option<SolverMode>,
    pub(crate) options: CheckOptions,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
enum Schema {
    #[serde(rename = "model-workbench/check/v2")]
    CheckV2,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct Engine {
    version: &'static str,
    revision: Option<&'static str>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct SelectionRequest<'a> {
    scenario: &'a str,
    property: &'a str,
    solver: Option<SolverMode>,
    work_limit: WorkUnits,
    generation: GenerationMode,
    execution: ExecutionMode,
    symmetry: Option<&'a CanonicalRows>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(extend("not" = serde_json::json!({"required": ["result", "diagnostic"]}))))]
struct Report<'a> {
    schema: Schema,
    engine: Engine,
    source_sha256: Option<&'a str>,
    request: SelectionRequest<'a>,
    #[serde(flatten)]
    check: Check<'a>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
enum Check<'a> {
    Checked { result: CheckResultV2<'a> },
    Error { diagnostic: DiagnosticReport<'a> },
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct DiagnosticReport<'a> {
    kind: DiagnosticKind,
    message: &'a str,
    span: Option<Span>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct Span {
    start: WorkUnits,
    end: WorkUnits,
}

pub(crate) fn run(mut out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut source_sha256 = None;
    let result = result_json::source(&request.model, Some(&mut source_sha256)).and_then(|doc| {
        check_with_verified_solver(
            &doc,
            &request.scenario,
            &request.property,
            &request.options,
            request.solver,
        )
    });
    let check = match &result {
        Ok(result) => Check::Checked {
            result: CheckResultV2::from(result),
        },
        Err(error) => Check::Error {
            diagnostic: DiagnosticReport {
                kind: error.kind,
                message: &error.message,
                span: error.span.as_ref().map(|span| Span {
                    start: WorkUnits(span.start as u64),
                    end: WorkUnits(span.end as u64),
                }),
            },
        },
    };
    let report = Report {
        schema: Schema::CheckV2,
        engine: Engine {
            version: env!("CARGO_PKG_VERSION"),
            revision: option_env!("MODEL_WORKBENCH_REVISION"),
        },
        source_sha256: source_sha256.as_deref(),
        request: SelectionRequest {
            scenario: &request.scenario,
            property: &request.property,
            solver: request.solver,
            work_limit: WorkUnits(request.options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT)),
            generation: request.options.generation,
            execution: request.options.execution,
            symmetry: request.options.symmetry.as_ref(),
        },
        check,
    };
    serde_json::to_writer(&mut out, &report).map_err(|error| output_error(error.into()))?;
    writeln!(out).map_err(output_error)?;
    result.map(|report| exit_code(&report))
}

#[cfg(test)]
mod schema;

fn exit_code(report: &SolverCheckReport) -> u8 {
    match report.verdict() {
        SolverVerdict::Query(outcome) => {
            let judgement = report.expectation().map(|expected| expected.judge(outcome));
            Status::from_verdict(outcome, judgement).code()
        }
        _ => 2,
    }
}
