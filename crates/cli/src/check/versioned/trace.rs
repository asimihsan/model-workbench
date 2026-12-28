//! Publish a replayable trace from a completed check.

use std::path::Path;

use model_workbench::{Diagnostic, SolverCheckReport, SolverEvidence, encode_trace};
use serde::Serialize;

use super::DiagnosticReport;
use crate::{files, result_json};

type Export = Result<Option<String>, Diagnostic>;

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

pub(super) fn export(path: &Path, report: Option<&SolverCheckReport>) -> Export {
    let Some(SolverEvidence::Exhaustive(report)) = report.map(|report| &report.evidence) else {
        return Ok(None);
    };
    if report.witness.is_none() {
        return Ok(None);
    }
    let bytes = encode_trace(report)?;
    files::publish(path, &bytes)?;
    Ok(Some(result_json::sha256(&bytes)))
}

#[cfg(test)]
pub(super) fn receipt_requires_witness() -> serde_json::Value {
    serde_json::json!({
        "if": {
            "required": ["trace"],
            "properties": {"trace": {"properties": {"status": {"enum": ["saved", "failed"]}}}}
        },
        "then": {
            "required": ["result"],
            "properties": {
                "status": {"const": "checked"},
                "result": {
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
                }
            }
        }
    })
}
