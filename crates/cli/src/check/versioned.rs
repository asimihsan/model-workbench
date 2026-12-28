//! Versioned output for declared single checks and batches.

use std::{io::Write, path::PathBuf};

use model_workbench::{
    CanonicalRows, CheckOptions, CheckResultV2, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind,
    ExecutionMode, GenerationMode, Instance, SolverCheckReport, SolverMode, SolverVerdict,
    WorkUnits, check_pinned_with_solver, check_with_retained_proof, check_with_verified_solver,
    decode_instance,
};
use serde::Serialize;

use crate::{
    exit::{Status, note_expectation_failure},
    files, output_error, result_json,
};

mod artifact;
pub(crate) mod batch;
mod proof;
mod text;

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) json: bool,
    pub(crate) scenario: String,
    pub(crate) property: String,
    pub(crate) solver: Option<SolverMode>,
    pub(crate) options: CheckOptions,
    pub(crate) proof_out: Option<PathBuf>,
    pub(crate) trace: Option<PathBuf>,
    pub(crate) instance: Option<PathBuf>,
    pub(crate) instance_out: Option<PathBuf>,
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

impl Engine {
    fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            revision: option_env!("MODEL_WORKBENCH_REVISION"),
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct SelectionRequest<'a> {
    scenario: &'a str,
    property: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pinned: Option<PinnedRequest<'a>>,
    #[serde(flatten)]
    options: RequestedOptions<'a>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct PinnedRequest<'a> {
    instance: Option<&'a Instance>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct RequestedOptions<'a> {
    solver: Option<SolverMode>,
    work_limit: WorkUnits,
    generation: GenerationMode,
    execution: ExecutionMode,
    symmetry: Option<&'a CanonicalRows>,
}

impl<'a> RequestedOptions<'a> {
    fn new(solver: Option<SolverMode>, options: &'a CheckOptions) -> Self {
        Self {
            solver,
            work_limit: WorkUnits(options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT)),
            generation: options.generation,
            execution: options.execution,
            symmetry: options.symmetry.as_ref(),
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(extend(
    "not" = serde_json::json!({"required": ["result", "diagnostic"]}),
    "if" = proof::receipt_requires_result(),
    "then" = proof::matching_checked_phase(),
    "allOf" = [artifact::trace_requires_witness(), artifact::configuration_requires_instance(), schema::pinned_requires_exhaustive()]
)))]
struct Report<'a> {
    schema: Schema,
    engine: Engine,
    source_sha256: Option<&'a str>,
    request: SelectionRequest<'a>,
    #[serde(flatten)]
    check: Check<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proof: Option<proof::Publication<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trace: Option<artifact::Publication<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    configuration: Option<artifact::Publication<'a>>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
enum Check<'a> {
    Checked { result: Box<CheckResultV2<'a>> },
    Error { diagnostic: DiagnosticReport<'a> },
}

impl<'a> From<&'a Result<SolverCheckReport, Diagnostic>> for Check<'a> {
    fn from(result: &'a Result<SolverCheckReport, Diagnostic>) -> Self {
        match result {
            Ok(result) => Self::Checked {
                result: Box::new(result.into()),
            },
            Err(error) => Self::Error {
                diagnostic: error.into(),
            },
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct DiagnosticReport<'a> {
    kind: DiagnosticKind,
    message: &'a str,
    span: Option<Span>,
}

impl<'a> From<&'a Diagnostic> for DiagnosticReport<'a> {
    fn from(error: &'a Diagnostic) -> Self {
        Self {
            kind: error.kind,
            message: &error.message,
            span: error.span.as_ref().map(|span| Span {
                start: WorkUnits(span.start as u64),
                end: WorkUnits(span.end as u64),
            }),
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct Span {
    start: WorkUnits,
    end: WorkUnits,
}

pub(crate) fn run(mut out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut source_sha256 = None;
    let mut pinned = None;
    let result = result_json::source(&request.model, Some(&mut source_sha256)).and_then(|doc| {
        if let Some(path) = request.instance.as_deref() {
            let instance = decode_instance(&doc, &files::instance(path)?)?;
            let instance = pinned.insert(instance);
            return check_pinned_with_solver(
                &doc,
                &request.scenario,
                &request.property,
                instance,
                &request.options,
                request.solver,
            );
        }
        let run = if request.proof_out.is_some() {
            check_with_retained_proof
        } else {
            check_with_verified_solver
        };
        run(
            &doc,
            &request.scenario,
            &request.property,
            &request.options,
            request.solver,
        )
    });
    let publication = request
        .proof_out
        .as_deref()
        .map(|path| proof::export(path, result.as_ref().ok()));
    let trace = request
        .trace
        .as_deref()
        .map(|path| artifact::trace(path, result.as_ref().ok()));
    let configuration = request
        .instance_out
        .as_deref()
        .map(|path| artifact::configuration(path, result.as_ref().ok()));
    let report = Report {
        schema: Schema::CheckV2,
        engine: Engine::current(),
        source_sha256: source_sha256.as_deref(),
        request: SelectionRequest {
            scenario: &request.scenario,
            property: &request.property,
            pinned: request.instance.as_ref().map(|_| PinnedRequest {
                instance: pinned.as_ref(),
            }),
            options: RequestedOptions::new(request.solver, &request.options),
        },
        check: (&result).into(),
        proof: publication.as_ref().map(proof::Publication::from),
        trace: trace.as_ref().map(artifact::Publication::from),
        configuration: configuration.as_ref().map(artifact::Publication::from),
    };
    if request.json {
        serde_json::to_writer(&mut out, &report).map_err(|error| output_error(error.into()))?;
        writeln!(out).map_err(output_error)?;
    } else if let Ok(checked) = &result {
        text::check(&mut out, checked, request.solver.is_some()).map_err(output_error)?;
        text::artifacts(&mut out, &report).map_err(output_error)?;
    }
    let publication_error = trace
        .as_ref()
        .and_then(|receipt| receipt.as_ref().err())
        .or_else(|| {
            configuration
                .as_ref()
                .and_then(|receipt| receipt.as_ref().err())
        })
        .or_else(|| {
            publication
                .as_ref()
                .and_then(|receipt| receipt.as_ref().err())
                .map(|(_, error)| error)
        });
    if let Some(error) = publication_error {
        if !request.json && request.solver.is_none() {
            // Preserve terminal diagnostic exit codes for legacy artifact errors.
            return Err(error.clone());
        }
        return Ok(2);
    }
    if !request.json
        && let Ok(checked) = &result
    {
        note_failed_expectation(checked);
    }
    result.map(|report| check_status(&report).map_or(2, Status::code))
}

#[cfg(test)]
mod schema;

fn check_status(report: &SolverCheckReport) -> Option<Status> {
    match report.verdict() {
        SolverVerdict::Query(outcome) => {
            let judgement = report.expectation().map(|expected| expected.judge(outcome));
            Some(Status::from_verdict(outcome, judgement))
        }
        _ => None,
    }
}

fn note_failed_expectation(report: &SolverCheckReport) {
    if check_status(report) == Some(Status::Failed)
        && let (Some(expectation), SolverVerdict::Query(outcome)) =
            (report.expectation(), report.verdict())
    {
        note_expectation_failure(report.selection(), expectation, outcome);
    }
}
