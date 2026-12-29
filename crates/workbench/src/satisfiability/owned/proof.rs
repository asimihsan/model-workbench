//! Independent replay tests a clause phase, without interpreting it as a
//! structural verdict or replacing typed replay of an admissibility witness.

use std::num::NonZeroU64;

use constraint_solver_conflict_graph_backend::boolean_clauses::{
    BooleanFormula, BooleanVerdict, LearningLimits, LearningProof, ProofError, ProofLimits,
    ProofRecordingLimits,
};

use crate::satisfiability::proof::{ProofRun, solver_source};
use crate::{
    Diagnostic, DiagnosticKind,
    satisfiability::{StructuralProof, StructuralProofPhase},
};

use super::{
    CLAUSE_LIMIT, LEARNED_CLAUSE_WIDTH, LITERAL_LIMIT, OwnedLearningMode, StructuralFormula,
    StructuralPhaseWork, bounded_formula,
};

/// A transcript that passed independent checking of one Boolean phase.
#[derive(Debug)]
pub struct CheckedStructuralProof {
    pub artifact: Vec<u8>,
    pub search: StructuralPhaseWork,
    pub checker: StructuralPhaseWork,
}

impl StructuralFormula {
    /// Generate and independently check a proof for one compiled clause phase.
    /// SAT yields no proof. A resource cutoff yields a distinct diagnostic.
    pub fn certify_phase(
        &self,
        phase: StructuralProofPhase,
        search: NonZeroU64,
        checker: u64,
    ) -> Result<Option<CheckedStructuralProof>, Diagnostic> {
        let formula = self.proof_phase(phase)?;
        let recorded = record_search(&formula, search)?;
        match recorded.answer.verdict {
            BooleanVerdict::Sat(_) => return Ok(None),
            BooleanVerdict::Unknown => {
                return Err(Diagnostic::new(
                    DiagnosticKind::Cutoff,
                    "proof search reached a limit",
                ));
            }
            BooleanVerdict::Unsupported => {
                return Err(Diagnostic::new(
                    DiagnosticKind::Unsupported,
                    "unsupported Boolean proof phase",
                ));
            }
            BooleanVerdict::Unsat => {}
        }
        let clauses = recorded.proof.map_err(proof_error)?.ok_or_else(|| {
            Diagnostic::new(DiagnosticKind::Evaluation, "UNSAT search yielded no proof")
        })?;
        let checked = formula
            .check_rup(&clauses, checker_limits(checker))
            .map_err(proof_error)?;
        let search = StructuralPhaseWork {
            limit: search.get(),
            used: recorded.answer.work.work,
        };
        let checker = StructuralPhaseWork {
            limit: checker,
            used: checked.work,
        };
        let artifact = self.encode_checked_transcript(phase, clauses, search, checker)?;
        Ok(Some(CheckedStructuralProof {
            artifact,
            search,
            checker,
        }))
    }

    pub(super) fn encode_checked_transcript(
        &self,
        phase: StructuralProofPhase,
        clauses: Vec<Vec<i32>>,
        search: StructuralPhaseWork,
        checker: StructuralPhaseWork,
    ) -> Result<Vec<u8>, Diagnostic> {
        self.encode_proof_with_run(
            &StructuralProof { phase, clauses },
            Some(ProofRun {
                solver_source: solver_source()?.to_owned(),
                search_work_limit: search.limit.to_string(),
                search_work_used: search.used.to_string(),
                checker_work_limit: checker.limit.to_string(),
                checker_work_used: checker.used.to_string(),
            }),
        )
    }

    /// Decode a saved proof for the requested phase and verify the contradiction.
    pub fn replay_proof(
        &self,
        bytes: &[u8],
        phase: StructuralProofPhase,
        work: u64,
    ) -> Result<StructuralPhaseWork, Diagnostic> {
        let (proof, recorded_work) = self.decode_proof_with_work(bytes, phase)?;
        let checked = self
            .proof_phase(phase)?
            .check_rup(&proof.clauses, checker_limits(work))
            .map_err(proof_error)?;
        if recorded_work.is_some_and(|expected| expected != checked.work) {
            return Err(Diagnostic::new(
                DiagnosticKind::InvalidReplay,
                "proof replay work disagrees with the recorded checker work",
            ));
        }
        Ok(StructuralPhaseWork {
            limit: work,
            used: checked.work,
        })
    }

    pub(super) fn proof_phase(
        &self,
        phase: StructuralProofPhase,
    ) -> Result<BooleanFormula, Diagnostic> {
        if phase == StructuralProofPhase::Facts {
            return bounded_formula(self.variables as usize, &self.clauses);
        }
        let mut clauses = self.clauses.clone();
        clauses.push(vec![self.target]);
        bounded_formula(self.variables as usize, &clauses)
    }
}

pub(in crate::satisfiability) fn record_search(
    formula: &BooleanFormula,
    work: NonZeroU64,
) -> Result<LearningProof, Diagnostic> {
    formula
        .solve_learning_with_proof(
            LearningLimits {
                work,
                learned_clauses: CLAUSE_LIMIT,
                learned_literals: LITERAL_LIMIT,
                learned_clause_width: LEARNED_CLAUSE_WIDTH,
            },
            OwnedLearningMode::Scan,
            ProofRecordingLimits {
                clauses: CLAUSE_LIMIT,
                literal_occurrences: LITERAL_LIMIT,
                clause_width: LEARNED_CLAUSE_WIDTH,
            },
        )
        .map_err(|error| Diagnostic::new(DiagnosticKind::Evaluation, error))
}

pub(in crate::satisfiability) fn checker_limits(work: u64) -> ProofLimits {
    ProofLimits {
        work,
        clauses: CLAUSE_LIMIT,
        literal_occurrences: LITERAL_LIMIT,
        clause_width: LEARNED_CLAUSE_WIDTH,
    }
}

pub(in crate::satisfiability) fn proof_error(error: ProofError) -> Diagnostic {
    let kind = match error {
        ProofError::Limit(_) | ProofError::Cutoff { .. } => DiagnosticKind::Cutoff,
        _ => DiagnosticKind::InvalidReplay,
    };
    Diagnostic::new(kind, error.to_string())
}
