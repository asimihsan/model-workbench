//! Publish replayable artifacts from a completed check.

use std::path::Path;

use model_workbench::{
    CheckReport, Diagnostic, QueryDescription, SolverCheckReport, SolverEvidence,
    encode_solver_instance, encode_trace,
};
use serde::Serialize;

use super::DiagnosticReport;
use crate::{files, result_json};

pub(super) type Export = Result<Option<String>, Diagnostic>;

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum Publication<'a> {
    Saved {
        #[cfg_attr(test, schemars(regex(pattern = "^[a-f0-9]{64}$")))]
        sha256: &'a str,
    },
    Failed {
        diagnostic: DiagnosticReport<'a>,
    },
    Unavailable,
}

impl<'a> From<&'a Export> for Publication<'a> {
    fn from(export: &'a Export) -> Self {
        match export {
            Ok(Some(sha256)) => Self::Saved { sha256 },
            Ok(None) => Self::Unavailable,
            Err(diagnostic) => Self::Failed {
                diagnostic: diagnostic.into(),
            },
        }
    }
}

pub(super) fn trace(path: &Path, report: Option<&SolverCheckReport>) -> Export {
    let Some(report) = trace_report(report) else {
        return Ok(None);
    };
    publish(path, encode_trace(report)?)
}

pub(super) fn batch_trace(
    directory: &Path,
    query: &QueryDescription,
    report: Option<&SolverCheckReport>,
) -> Export {
    let Some(report) = trace_report(report) else {
        return Ok(None);
    };
    let filename = format!("{}-{}.trace.json", query.scenario, query.property);
    let bytes = encode_trace(report)?;
    files::replace(&directory.join(filename), &bytes)?;
    Ok(Some(result_json::sha256(&bytes)))
}

fn trace_report(report: Option<&SolverCheckReport>) -> Option<&CheckReport> {
    let SolverEvidence::Exhaustive(report) = &report?.evidence else {
        return None;
    };
    report.witness.as_ref().map(|_| report.as_ref())
}

pub(super) fn configuration(path: &Path, report: Option<&SolverCheckReport>) -> Export {
    let Some(report) = report.filter(|report| report.instance().is_some()) else {
        return Ok(None);
    };
    publish(path, encode_solver_instance(report)?)
}

fn publish(path: &Path, bytes: Vec<u8>) -> Export {
    files::publish(path, &bytes)?;
    Ok(Some(result_json::sha256(&bytes)))
}

#[cfg(test)]
pub(super) fn configuration_requires_instance() -> serde_json::Value {
    use serde_json::json;

    receipt_matches_evidence(
        "configuration",
        json!({
            "required": ["instance", "verdict"],
            "properties": {
                "instance": {"type": "object"},
                "verdict": {"not": {"enum": ["no_admissible_configuration", "unsupported"]}}
            }
        }),
    )
}

#[cfg(test)]
pub(super) fn trace_requires_witness() -> serde_json::Value {
    use serde_json::json;

    receipt_matches_evidence(
        "trace",
        json!({
            "required": ["verdict", "evidence"],
            "properties": {
                "verdict": {"enum": ["found", "violation"]},
                "evidence": {
                    "required": ["kind", "witness"],
                    "properties": {
                        "kind": {"const": "exhaustive"},
                        "witness": {"type": "object"}
                    }
                }
            }
        }),
    )
}

#[cfg(test)]
fn receipt_matches_evidence(name: &str, result: serde_json::Value) -> serde_json::Value {
    use serde_json::json;

    let receipt_status = |status: serde_json::Value| {
        json!({
            "properties": {(name): {"properties": {"status": status}}}
        })
    };
    json!({
        "if": {"required": [name]},
        "then": {
            "if": {
                "required": ["result"],
                "properties": {"status": {"const": "checked"}, "result": result}
            },
            "then": receipt_status(json!({"enum": ["saved", "failed"]})),
            "else": receipt_status(json!({"const": "unavailable"}))
        }
    })
}
