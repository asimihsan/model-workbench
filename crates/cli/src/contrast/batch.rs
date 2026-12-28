//! CLI presentation for a bounded, source-bound batch of behavioral comparisons.

use std::io::Write;

use model_workbench::{
    BehaviorContrastRow, ContrastOptions, Diagnostic, DiagnosticKind,
    assess_behavior_contrast_batch,
};
use serde_json::json;

use super::{Request, ad_hoc, json as contrast_json, publication};
use crate::{args, files, output_error, result_json};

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
                contrast_json::write(
                    out,
                    &json!({
                        "schema": "model-workbench/contrast-batch/v1",
                        "engine": result_json::engine(),
                        "source_sha256": source_sha256,
                        "original_source_sha256": original_sha256,
                        "baseline": request.baseline,
                        "property": request.property,
                        "work_limit": request.work_limit.unwrap_or(model_workbench::DEFAULT_WORK_LIMIT).to_string(),
                        "known_work": "0",
                        "work_is_lower_bound": false,
                        "status": if error.kind == DiagnosticKind::Cutoff { "cutoff" } else { "error" },
                        "diagnostic": result_json::diagnostic(&error),
                        "rows": [],
                    }),
                )?;
            }
            return Err(error);
        }
    };

    let mut rows = Vec::with_capacity(alternatives.len());
    let mut failed = false;
    let mut incomplete = false;
    for (index, (alternative, row)) in alternatives.iter().zip(&batch.rows).enumerate() {
        let entry = match row {
            BehaviorContrastRow::Unstarted => {
                incomplete = true;
                json!({"alternative": alternative, "status": "unstarted"})
            }
            BehaviorContrastRow::Rejected(error) => {
                let cutoff = error.kind == DiagnosticKind::Cutoff;
                failed |= !cutoff;
                incomplete |= cutoff;
                json!({
                    "alternative": alternative,
                    "status": if cutoff { "cutoff" } else { "error" },
                    "diagnostic": result_json::diagnostic(error),
                })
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
                let publication_error = published.error();
                failed |= rendered["status"] == "error" || publication_error.is_some();
                incomplete |= rendered["status"] == "cutoff";
                json!({
                    "alternative": alternative,
                    "status": rendered["status"],
                    "contrast": rendered,
                    "publication_error": publication_error.as_ref().map(result_json::diagnostic),
                })
            }
        };
        rows.push(entry);
    }
    let status = if failed {
        "error"
    } else if incomplete {
        "cutoff"
    } else {
        "complete"
    };
    if request.json {
        contrast_json::write(
            out,
            &json!({
                "schema": "model-workbench/contrast-batch/v1",
                "engine": result_json::engine(),
                "source_sha256": source_sha256,
                "original_source_sha256": original_sha256,
                "baseline": request.baseline,
                "property": request.property,
                "work_limit": batch.work_limit.to_string(),
                "known_work": batch.known_work.to_string(),
                "work_is_lower_bound": batch.unknown_charge,
                "status": status,
                "rows": rows,
            }),
        )?;
    } else {
        writeln!(
            out,
            "batch {status} baseline={} property={}",
            request.baseline, request.property
        )
        .map_err(output_error)?;
        for row in &rows {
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
