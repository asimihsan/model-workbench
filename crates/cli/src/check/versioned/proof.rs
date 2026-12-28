//! Publish the transcript retained by the original check.

use std::path::Path;

use model_workbench::{Diagnostic, SolverCheckReport, satisfiability::StructuralProofPhase};
use serde::Serialize;

use super::DiagnosticReport;

pub(super) struct Receipt {
    phase: StructuralProofPhase,
    sha256: String,
}

type Export = Result<Option<Receipt>, (StructuralProofPhase, Diagnostic)>;

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum Publication<'a> {
    Saved {
        phase: StructuralProofPhase,
        sha256: &'a str,
    },
    Failed {
        phase: StructuralProofPhase,
        diagnostic: DiagnosticReport<'a>,
    },
    Unavailable,
}

impl<'a> From<&'a Export> for Publication<'a> {
    fn from(export: &'a Export) -> Self {
        match export {
            Ok(Some(receipt)) => Self::Saved {
                phase: receipt.phase,
                sha256: &receipt.sha256,
            },
            Ok(None) => Self::Unavailable,
            Err((phase, error)) => Self::Failed {
                phase: *phase,
                diagnostic: error.into(),
            },
        }
    }
}

#[cfg(feature = "owned-structural-solver")]
pub(super) fn export(path: &Path, report: Option<&SolverCheckReport>) -> Export {
    use model_workbench::{DiagnosticKind, SolverEvidence};

    let Some(SolverEvidence::VerifiedOwned(owned)) = report.map(|item| &item.evidence) else {
        return Ok(None);
    };
    let Some(proof) = &owned.evidence.contradiction else {
        return Ok(None);
    };
    if let Some(error) = &proof.artifact_error {
        return Err((proof.phase, error.clone()));
    }
    let bytes = proof.artifact.as_deref().ok_or_else(|| {
        (
            proof.phase,
            Diagnostic {
                kind: DiagnosticKind::Evaluation,
                message: "the checked proof transcript was not retained".into(),
                span: None,
            },
        )
    })?;
    crate::files::publish(path, bytes).map_err(|error| (proof.phase, error))?;
    Ok(Some(Receipt {
        phase: proof.phase,
        sha256: crate::result_json::sha256(bytes),
    }))
}

#[cfg(not(feature = "owned-structural-solver"))]
pub(super) fn export(_path: &Path, _report: Option<&SolverCheckReport>) -> Export {
    Ok(None)
}

#[cfg(test)]
pub(super) fn receipt_requires_result() -> serde_json::Value {
    serde_json::json!({
        "required": ["proof"],
        "properties": {"proof": {
            "type": "object",
            "required": ["status"],
            "properties": {"status": {"enum": ["saved", "failed"]}}
        }}
    })
}

#[cfg(test)]
pub(super) fn matching_checked_phase() -> serde_json::Value {
    use serde_json::json;

    let phases = ["target", "facts"].map(|phase| json!({
        "properties": {
            "proof": {"properties": {"phase": {"const": phase}}},
            "result": {"required": ["evidence"], "properties": {"evidence": {
                "required": ["basis", "kind"],
                "properties": {
                    "kind": {"const": "structural_sat"},
                    "basis": {
                        "required": ["kind", "phase"],
                        "properties": {"kind": {"const": "checked_contradiction"}, "phase": {"const": phase}}
                    }
                }
            }}}
        }
    }));
    json!({"required": ["result"], "properties": {"status": {"const": "checked"}}, "anyOf": phases})
}
