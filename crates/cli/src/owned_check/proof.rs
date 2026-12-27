use std::{num::NonZeroU64, path::Path};

use super::{
    Request,
    report::{Basis, ProofPublication, Report},
};
use crate::{
    files,
    result_json::{self, WorkUnits},
};
use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document,
    satisfiability::{OwnedStructuralAnswer, StructuralProofPhase, compile},
};

pub(super) fn publish(
    document: &Document,
    request: &Request,
    path: &Path,
    answer: &OwnedStructuralAnswer,
    report: &mut Report<'_>,
) -> Result<(), Diagnostic> {
    use OwnedStructuralAnswer as Answer;
    let (phase, basis) = match answer {
        Answer::Holds | Answer::NoMatch => (
            StructuralProofPhase::Target,
            Basis::CheckedTargetProofAndTypedFactsWitness,
        ),
        Answer::NoAdmissibleConfiguration => {
            (StructuralProofPhase::Facts, Basis::CheckedFactsProof)
        }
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
        Ok::<_, Diagnostic>(ProofPublication::Saved {
            phase,
            sha256: result_json::sha256(&checked.artifact),
            work_limit: WorkUnits(limit),
            search: checked.search.into(),
            checker: checked.checker.into(),
        })
    })();
    match result {
        Ok(receipt) => {
            report.proof = Some(receipt);
            report.evidence_basis = Some(basis);
            Ok(())
        }
        Err(error) => {
            report.proof = Some(ProofPublication::Failed {
                phase,
                work_limit: WorkUnits(limit),
                diagnostic: result_json::diagnostic(&error),
            });
            Err(error)
        }
    }
}
