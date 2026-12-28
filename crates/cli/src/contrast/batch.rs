//! CLI presentation for a bounded, source-bound batch of behavioral comparisons.

use std::{borrow::Cow, io::Write};

use model_workbench::{
    BehaviorContrastRow, ContrastOptions, ContrastStatus, Diagnostic, DiagnosticKind,
    assess_behavior_contrast_batch,
};
use model_workbench_protocol::{
    WorkUnits,
    check::v2::DiagnosticReport,
    contrast::v1::{BatchReport, BatchRow, BatchRowStatus, BatchSchema, ReportStatus, ReportedRow},
};
use serde_json::Value;

use super::{Request, ad_hoc, json as contrast_json, publication};
use crate::{args, check::versioned, files, output_error};

fn prepare(
    request: &Request,
    alternatives: &[&str],
    source_sha256: &mut Option<String>,
    original_sha256: &mut Option<String>,
) -> Result<model_workbench::BehaviorContrastBatch, Diagnostic> {
    if request.instance.is_some() {
        return Err(Diagnostic {
            kind: DiagnosticKind::Unsupported,
            message: "behavior contrast requires fixed scenarios".into(),
            span: None,
        });
    }
    let unique: std::collections::BTreeSet<_> = alternatives.iter().copied().collect();
    if unique.len() != alternatives.len() || unique.contains(request.baseline.as_str()) {
        return Err(args::input(
            "contrast alternatives must be distinct from each other and the baseline",
        ));
    }

    let document = ad_hoc::document(request, source_sha256, original_sha256)?;
    let baseline_trace = request
        .baseline_trace
        .as_deref()
        .map(files::trace)
        .transpose()?;
    assess_behavior_contrast_batch(
        &document,
        &request.property,
        &request.baseline,
        alternatives,
        &ContrastOptions {
            work_limit: request.work_limit,
            baseline_trace: baseline_trace.as_deref(),
            observables: &request.observables,
            ..Default::default()
        },
    )
}

pub(super) fn run(out: &mut impl Write, request: &Request) -> Result<u8, Diagnostic> {
    let alternatives: Vec<_> = request.alternatives().collect();
    let mut source_sha256 = None;
    let mut original_sha256 = None;
    let batch = prepare(
        request,
        &alternatives,
        &mut source_sha256,
        &mut original_sha256,
    );
    let batch = match batch {
        Ok(batch) => batch,
        Err(error) => {
            if request.json {
                write_report(
                    out,
                    BatchReport {
                        schema: BatchSchema::ContrastBatchV1,
                        engine: versioned::engine(),
                        source_sha256: source_sha256.map(Cow::Owned),
                        original_source_sha256: original_sha256.map(Cow::Owned),
                        baseline: request.baseline.as_str().into(),
                        property: request.property.as_str().into(),
                        work_limit: WorkUnits(
                            request
                                .work_limit
                                .unwrap_or(model_workbench::DEFAULT_WORK_LIMIT),
                        ),
                        known_work: WorkUnits(0),
                        work_is_lower_bound: false,
                        status: diagnostic_status(&error),
                        diagnostic: Some(versioned::diagnostic(&error)),
                        rows: Vec::new(),
                    },
                )?;
            }
            return Err(error);
        }
    };

    let mut rows = Vec::with_capacity(alternatives.len());
    let mut failed = false;
    let mut incomplete = false;
    for (index, (alternative, row)) in alternatives.iter().zip(&batch.rows).enumerate() {
        let (status, diagnostic, reported) = match row {
            BehaviorContrastRow::Unstarted => {
                incomplete = true;
                (BatchRowStatus::Unstarted, None, None)
            }
            BehaviorContrastRow::Rejected(error) => {
                let cutoff = error.kind == DiagnosticKind::Cutoff;
                failed |= !cutoff;
                incomplete |= cutoff;
                (
                    diagnostic_status(error).into(),
                    Some(versioned::diagnostic(error)),
                    None,
                )
            }
            BehaviorContrastRow::Report(report) => {
                let mut row_request = request.clone();
                row_request.alternative = (*alternative).to_owned();
                row_request.work_limit = Some(report.work_limit);
                let directory = request
                    .trace_dir
                    .as_ref()
                    .map(|dir| dir.join(format!("{:02}", index + 1)));
                let published = publication::save(directory.as_deref(), Some(report));
                let rendered = contrast_json::document(
                    &row_request,
                    source_sha256.clone(),
                    original_sha256.clone(),
                    None,
                    Ok(report),
                    &published,
                    None,
                );
                let publication_error = published.error().map(owned_diagnostic);
                let status = match report.status {
                    ContrastStatus::Complete => BatchRowStatus::Complete,
                    ContrastStatus::Cutoff(_) => BatchRowStatus::Cutoff,
                    ContrastStatus::Error(_) => BatchRowStatus::Error,
                };
                failed |= status == BatchRowStatus::Error || publication_error.is_some();
                incomplete |= status == BatchRowStatus::Cutoff;
                (
                    status,
                    None,
                    Some(ReportedRow {
                        contrast: rendered,
                        publication_error,
                    }),
                )
            }
        };
        rows.push(BatchRow {
            alternative: (*alternative).into(),
            status,
            diagnostic,
            reported,
        });
    }
    let (status, status_text) = if failed {
        (ReportStatus::Error, "error")
    } else if incomplete {
        (ReportStatus::Cutoff, "cutoff")
    } else {
        (ReportStatus::Complete, "complete")
    };
    if request.json {
        write_report(
            out,
            BatchReport {
                schema: BatchSchema::ContrastBatchV1,
                engine: versioned::engine(),
                source_sha256: source_sha256.map(Cow::Owned),
                original_source_sha256: original_sha256.map(Cow::Owned),
                baseline: request.baseline.as_str().into(),
                property: request.property.as_str().into(),
                work_limit: WorkUnits(batch.work_limit),
                known_work: WorkUnits(batch.known_work),
                work_is_lower_bound: batch.unknown_charge,
                status,
                diagnostic: None,
                rows,
            },
        )?;
    } else {
        writeln!(
            out,
            "batch {status_text} baseline={} property={}",
            request.baseline, request.property
        )
        .map_err(output_error)?;
        for row in &rows {
            let row = serde_json::to_value(row).map_err(|error| output_error(error.into()))?;
            writeln!(
                out,
                "alternative={} status={} disposition={} blocked_call={} first_different_state={}",
                row["alternative"],
                row["status"],
                row["contrast"]["assessment"]["disposition"],
                row["contrast"]["assessment"]["path"]["blocked_step"]["call"],
                row["contrast"]["assessment"]["path"]["first_different_state"],
            )
            .map_err(output_error)?;
            for diagnostic in [
                &row["diagnostic"],
                &row["contrast"]["diagnostic"],
                &row["publication_error"],
            ] {
                if let Some(message) = diagnostic["message"].as_str() {
                    writeln!(out, "  diagnostic={message:?}").map_err(output_error)?;
                }
            }
        }
    }
    Ok(if failed {
        2
    } else if incomplete {
        3
    } else {
        0
    })
}

fn diagnostic_status(error: &Diagnostic) -> ReportStatus {
    if error.kind == DiagnosticKind::Cutoff {
        ReportStatus::Cutoff
    } else {
        ReportStatus::Error
    }
}

fn owned_diagnostic(error: Diagnostic) -> DiagnosticReport<'static> {
    let DiagnosticReport { kind, span, .. } = versioned::diagnostic(&error);
    DiagnosticReport {
        kind,
        span,
        message: Cow::Owned(error.message),
    }
}

fn write_report(out: &mut impl Write, report: BatchReport<'_, Value>) -> Result<(), Diagnostic> {
    let document = serde_json::to_value(report).map_err(|error| output_error(error.into()))?;
    contrast_json::write(out, &document)
}
