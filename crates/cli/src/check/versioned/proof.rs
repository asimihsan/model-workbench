//! Publish the transcript retained by the original check.

use std::path::Path;

use model_workbench::{Diagnostic, SolverCheckReport, satisfiability::StructuralProofPhase};
pub(super) use model_workbench_protocol::check::v2::ProofPublication as Publication;

use super::diagnostic;

pub(super) struct Receipt {
    phase: StructuralProofPhase,
    sha256: String,
}

type Export = Result<Option<Receipt>, (StructuralProofPhase, Diagnostic)>;

pub(super) fn publication(export: &Export) -> Publication<'_> {
    match export {
        Ok(Some(receipt)) => Publication::Saved {
            phase: receipt.phase,
            sha256: receipt.sha256.as_str().into(),
        },
        Ok(None) => Publication::Unavailable,
        Err((phase, error)) => Publication::Failed {
            phase: *phase,
            diagnostic: diagnostic(error),
        },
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
