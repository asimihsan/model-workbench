//! Versioned output for declared single checks and batches.

use std::{borrow::Cow, io::Write, path::PathBuf};

use model_workbench::{
    CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic, SolverCheckReport, SolverMode, SolverVerdict,
    WorkUnits, check_pinned_with_solver, check_with_retained_proof, check_with_verified_solver,
    decode_instance,
};
use model_workbench_protocol::check::v2::{
    Check, DiagnosticReport, Engine, PinnedRequest, QueryOrigin, Report, RequestedOptions,
    SelectionRequest, SingleSchema, Span,
};

use crate::{
    exit::{Status, note_expectation_failure},
    files, output_error, result_json,
};

pub(super) mod artifact;
pub(crate) mod batch;
mod proof;
mod text;

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) output: crate::check::Output,
    pub(crate) scenario: String,
    pub(crate) property: String,
    pub(crate) solver: Option<SolverMode>,
    pub(crate) options: CheckOptions,
    pub(crate) proof_out: Option<PathBuf>,
    pub(crate) trace: Option<PathBuf>,
    pub(crate) replace_trace: bool,
    pub(crate) instance: Option<PathBuf>,
    pub(crate) instance_out: Option<PathBuf>,
    pub(crate) declared_or_ad_hoc: bool,
    pub(crate) derived_model: Option<PathBuf>,
}

pub(crate) fn engine() -> Engine<'static> {
    Engine {
        version: env!("CARGO_PKG_VERSION").into(),
        revision: option_env!("MODEL_WORKBENCH_REVISION").map(Into::into),
    }
}

fn requested(solver: Option<SolverMode>, options: &CheckOptions) -> RequestedOptions<'_> {
    RequestedOptions {
        solver: solver.map(Into::into),
        work_limit: WorkUnits(options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT)),
        generation: options.generation,
        execution: options.execution.into(),
        symmetry: options.symmetry.as_ref().map(Cow::Borrowed),
    }
}

pub(crate) fn check(result: &Result<SolverCheckReport, Diagnostic>) -> Check<'_> {
    match result {
        Ok(result) => Check::Checked {
            result: Box::new(result.into()),
        },
        Err(error) => Check::Error {
            diagnostic: diagnostic(error),
        },
    }
}

pub(crate) fn diagnostic(error: &Diagnostic) -> DiagnosticReport<'_> {
    DiagnosticReport {
        kind: error.kind,
        message: error.message.as_str().into(),
        span: error.span.as_ref().map(|span| Span {
            start: WorkUnits(span.start as u64),
            end: WorkUnits(span.end as u64),
        }),
    }
}

pub(crate) fn run(mut out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut source_sha256 = None;
    let mut pinned = None;
    let mut query_origin = request
        .declared_or_ad_hoc
        .then_some(QueryOrigin::Unresolved {});
    let result = (|| {
        let doc = if request.declared_or_ad_hoc {
            let bytes = files::source_bytes(&request.model)?;
            let original_source = result_json::sha256(&bytes);
            source_sha256 = Some(original_source.clone());
            let source = files::source_text(&request.model, &bytes)?;
            let (derived, doc) = model_workbench::prepare_declared_or_ad_hoc(
                source,
                &request.scenario,
                &request.property,
            )?;
            if let Some(derived) = derived {
                source_sha256 = Some(doc.source_sha256().to_owned());
                query_origin = Some(QueryOrigin::Synthesized {
                    original_source_sha256: original_source.into(),
                });
                super::publish_derived(
                    &derived,
                    request.derived_model.as_deref(),
                    request.instance.is_some(),
                    [
                        request.trace.as_deref(),
                        request.instance_out.as_deref(),
                        request.proof_out.as_deref(),
                    ],
                )?;
                if !request.output.is_json() {
                    crate::note("query synthesized without an expectation");
                }
            } else {
                query_origin = Some(QueryOrigin::Declared {});
            }
            doc
        } else {
            result_json::source(&request.model, Some(&mut source_sha256))?
        };
        if request.replace_trace
            && let Some(path) = request.trace.as_deref()
        {
            super::trace_output::check_aliases(
                path,
                [
                    request.proof_out.as_deref(),
                    request.instance_out.as_deref(),
                    request.derived_model.as_deref(),
                ]
                .into_iter()
                .flatten(),
            )?;
        }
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
    })();
    let publication = request
        .proof_out
        .as_deref()
        .map(|path| proof::export(path, result.as_ref().ok()));
    let trace = request.trace.as_deref().map(|path| {
        artifact::trace(
            path,
            result.as_ref().ok(),
            request.replace_trace,
            [
                Some(request.model.as_path()),
                request.instance.as_deref(),
                request.proof_out.as_deref(),
                request.instance_out.as_deref(),
                request.derived_model.as_deref(),
            ]
            .into_iter()
            .flatten(),
        )
    });
    let configuration = request
        .instance_out
        .as_deref()
        .map(|path| artifact::configuration(path, result.as_ref().ok()));
    let report = Report {
        schema: SingleSchema::CheckV2,
        engine: engine(),
        source_sha256: source_sha256.as_deref().map(Into::into),
        request: SelectionRequest {
            scenario: request.scenario.as_str().into(),
            property: request.property.as_str().into(),
            pinned: request.instance.as_ref().map(|_| PinnedRequest {
                instance: pinned.as_ref().map(Cow::Borrowed),
            }),
            query_origin,
            options: requested(request.solver, &request.options),
        },
        check: check(&result),
        proof: publication.as_ref().map(proof::publication),
        trace: trace.as_ref().map(artifact::publication),
        configuration: configuration.as_ref().map(artifact::publication),
    };
    if request.output.is_json() {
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
        if !request.output.is_json() && request.solver.is_none() {
            // Preserve terminal diagnostic exit codes for legacy artifact errors.
            return Err(error.clone());
        }
        return Ok(2);
    }
    if !request.output.is_json()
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
