use std::{num::NonZeroU64, path::Path};

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document,
    satisfiability::{OwnedStructuralAnswer, StructuralProofPhase, compile},
};
use serde_json::{Value, json};

use super::Request;
use crate::{files, result_json};

pub(super) fn publish(
    document: &Document,
    request: &Request,
    path: &Path,
    answer: &OwnedStructuralAnswer,
    report: &mut Value,
) -> Result<(), Diagnostic> {
    use OwnedStructuralAnswer as Answer;
    let (phase, basis) = match answer {
        Answer::Holds | Answer::NoMatch => (
            StructuralProofPhase::Target,
            "checked_target_proof_and_typed_facts_witness",
        ),
        Answer::NoAdmissibleConfiguration => (StructuralProofPhase::Facts, "checked_facts_proof"),
        Answer::Match { .. }
        | Answer::Violation { .. }
        | Answer::Cutoff
        | Answer::LearnedStorageCutoff
        | Answer::Unsupported => return Ok(()),
    };
    let limit = request.proof_work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let result = (|| {
        let search = NonZeroU64::new(limit / 2).ok_or_else(|| Diagnostic {
            kind: DiagnosticKind::Cutoff,
            message: "proof work allowance exhausted".into(),
            span: None,
        })?;
        let formula = compile(document, &request.scenario, &request.property)?;
        let checked = formula
            .certify_phase(phase, search, limit - search.get())?
            .ok_or_else(|| Diagnostic {
                kind: DiagnosticKind::Evaluation,
                message: "certification phase disagrees with the completed structural check".into(),
                span: None,
            })?;
        files::publish(path, &checked.artifact)?;
        Ok::<_, Diagnostic>(json!({
            "status": "saved",
            "phase": phase,
            "sha256": result_json::sha256(&checked.artifact),
            "work_limit": limit.to_string(),
            "search": { "limit": checked.search.limit.to_string(), "used": checked.search.used.to_string() },
            "checker": { "limit": checked.checker.limit.to_string(), "used": checked.checker.used.to_string() },
        }))
    })();
    match result {
        Ok(receipt) => {
            report["proof"] = receipt;
            report["evidence_basis"] = json!(basis);
            Ok(())
        }
        Err(error) => {
            report["proof"] = json!({
                "status": "failed",
                "phase": phase,
                "work_limit": limit.to_string(),
                "diagnostic": result_json::diagnostic(&error),
            });
            Err(error)
        }
    }
}
