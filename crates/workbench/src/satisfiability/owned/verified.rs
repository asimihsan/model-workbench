//! Search each necessary phase once and certify the contradiction that
//! supports the returned verdict.

use std::num::NonZeroU64;

use constraint_solver_conflict_graph_backend::boolean_clauses::{
    BooleanFormula, BooleanVerdict, LearningStop, ProofError,
};

use crate::{Diagnostic, DiagnosticKind, Document, Instance, Outcome};

use super::{
    OwnedStructuralAnswer as Answer, StructuralFormula, StructuralPhaseWork, compile,
    proof::{checker_limits, record_search},
};
use crate::satisfiability::StructuralProofPhase as Phase;

/// Work contract for one verified run. Each phase gets the unspent work
/// from the same allowance. Compilation and artifact encoding have
/// independent fixed size bounds.
pub const VERIFIED_STRUCTURAL_WORK_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum VerifiedStructuralCutoff {
    Search(Phase),
    TypedVerification,
    ProofRecording(Phase),
    ProofChecking(Phase),
}

#[derive(Debug)]
#[non_exhaustive]
pub struct VerifiedContradiction {
    pub phase: Phase,
    pub artifact: Option<Vec<u8>>,
    /// Encoding can fail after the independent checker has accepted the proof.
    pub artifact_error: Option<Diagnostic>,
}

#[derive(Debug)]
#[non_exhaustive]
pub struct VerifiedStructuralCheck {
    pub answer: Answer,
    pub instance: Option<Instance>,
    pub contradiction: Option<VerifiedContradiction>,
    pub cutoff: Option<VerifiedStructuralCutoff>,
    pub work_limit: u64,
    pub target: Option<StructuralPhaseWork>,
    pub facts: Option<StructuralPhaseWork>,
    pub verification: Option<StructuralPhaseWork>,
    pub proof_verification: Option<StructuralPhaseWork>,
}

impl VerifiedStructuralCheck {
    pub fn work_used(&self) -> u64 {
        [
            self.target,
            self.facts,
            self.verification,
            self.proof_verification,
        ]
        .into_iter()
        .flatten()
        .map(|phase| phase.used)
        .sum()
    }

    fn remaining(&self) -> u64 {
        self.work_limit - self.work_used()
    }

    fn stop(&mut self, cutoff: VerifiedStructuralCutoff) -> Answer {
        self.cutoff = Some(cutoff);
        Answer::Cutoff
    }
}

struct PendingProof {
    phase: Phase,
    formula: BooleanFormula,
    clauses: Result<Option<Vec<Vec<i32>>>, ProofError>,
    search: StructuralPhaseWork,
}

enum Search {
    Sat(Vec<bool>),
    Unsat(PendingProof),
    Stopped(Answer),
}

struct Check<'a> {
    document: &'a Document,
    formula: StructuralFormula,
    retain_proof: bool,
    result: VerifiedStructuralCheck,
}

impl Check<'_> {
    fn search(&mut self, phase: Phase) -> Result<Search, Diagnostic> {
        let Some(limit) = NonZeroU64::new(self.result.remaining()) else {
            return Ok(Search::Stopped(
                self.result.stop(VerifiedStructuralCutoff::Search(phase)),
            ));
        };
        let formula = self.formula.proof_phase(phase)?;
        let recorded = record_search(&formula, limit)?;
        let search = measure(limit.get(), recorded.answer.work.work)?;
        match phase {
            Phase::Target => self.result.target = Some(search),
            Phase::Facts => self.result.facts = Some(search),
        }
        Ok(match (recorded.answer.verdict, recorded.answer.cutoff) {
            (BooleanVerdict::Sat(assignment), None) => Search::Sat(assignment),
            (BooleanVerdict::Unsat, None) => Search::Unsat(PendingProof {
                phase,
                formula,
                clauses: recorded.proof,
                search,
            }),
            (BooleanVerdict::Unsupported, None) => Search::Stopped(Answer::Unsupported),
            (BooleanVerdict::Unknown, Some(LearningStop::Work)) => {
                Search::Stopped(self.result.stop(VerifiedStructuralCutoff::Search(phase)))
            }
            (BooleanVerdict::Unknown, Some(LearningStop::LearnedStorage)) => {
                self.result.cutoff = Some(VerifiedStructuralCutoff::Search(phase));
                Search::Stopped(Answer::LearnedStorageCutoff)
            }
            _ => {
                return Err(evaluation(
                    "owned verdict disagrees with search termination",
                ));
            }
        })
    }

    fn check_assignment(
        &mut self,
        assignment: &[bool],
        target: bool,
    ) -> Result<Option<(Outcome, Instance)>, Diagnostic> {
        let limit = self.result.remaining();
        let checked =
            self.formula
                .verify_configuration(self.document, assignment, Some(limit), target)?;
        self.result.verification = Some(measure(limit, checked.work)?);
        match (checked.outcome, checked.instance, target) {
            (Outcome::InstanceFound | Outcome::Violation, Some(instance), true)
            | (Outcome::InstanceNotFound | Outcome::Holds, Some(instance), false) => {
                Ok(Some((checked.outcome, instance)))
            }
            (Outcome::Cutoff, None, _) => {
                self.result
                    .stop(VerifiedStructuralCutoff::TypedVerification);
                Ok(None)
            }
            _ => Err(evaluation(
                "typed verification disagrees with the search phase",
            )),
        }
    }

    fn check_proof(&mut self, pending: PendingProof) -> Result<bool, Diagnostic> {
        let PendingProof {
            phase,
            formula,
            clauses,
            search,
        } = pending;
        let clauses = match clauses {
            Ok(Some(clauses)) => clauses,
            Err(ProofError::Limit(_)) => {
                self.result
                    .stop(VerifiedStructuralCutoff::ProofRecording(phase));
                return Ok(false);
            }
            Ok(None) => return Err(evaluation("UNSAT search yielded no proof")),
            Err(error) => return Err(evaluation(error.to_string())),
        };
        let limit = self.result.remaining();
        let checker = match formula.check_rup(&clauses, checker_limits(limit)) {
            Ok(checked) => measure(limit, checked.work)?,
            Err(ProofError::Cutoff { work }) => {
                self.result.proof_verification = Some(measure(limit, work)?);
                self.result
                    .stop(VerifiedStructuralCutoff::ProofChecking(phase));
                return Ok(false);
            }
            Err(error) => return Err(evaluation(error.to_string())),
        };
        self.result.proof_verification = Some(checker);
        let mut contradiction = VerifiedContradiction {
            phase,
            artifact: None,
            artifact_error: None,
        };
        if self.retain_proof {
            match self
                .formula
                .encode_checked_transcript(phase, clauses, search, checker)
            {
                Ok(artifact) => contradiction.artifact = Some(artifact),
                Err(error) => contradiction.artifact_error = Some(error),
            }
        }
        self.result.contradiction = Some(contradiction);
        Ok(true)
    }

    fn run(&mut self) -> Result<Answer, Diagnostic> {
        let target = match self.search(Phase::Target)? {
            Search::Stopped(answer) => return Ok(answer),
            Search::Unsat(proof) => proof,
            Search::Sat(assignment) => {
                let Some((outcome, instance)) = self.check_assignment(&assignment, true)? else {
                    return Ok(Answer::Cutoff);
                };
                self.result.instance = Some(instance);
                return Ok(if outcome == Outcome::Violation {
                    Answer::Violation { assignment }
                } else {
                    Answer::Match { assignment }
                });
            }
        };
        // At most the target and facts recordings can coexist. Both have
        // fixed transcript bounds. Only one needs to be checked.
        match self.search(Phase::Facts)? {
            Search::Stopped(answer) => Ok(answer),
            Search::Unsat(facts) => {
                drop(target);
                if self.check_proof(facts)? {
                    Ok(Answer::NoAdmissibleConfiguration)
                } else {
                    Ok(Answer::Cutoff)
                }
            }
            Search::Sat(assignment) => {
                let Some((outcome, instance)) = self.check_assignment(&assignment, false)? else {
                    return Ok(Answer::Cutoff);
                };
                if !self.check_proof(target)? {
                    return Ok(Answer::Cutoff);
                }
                self.result.instance = Some(instance);
                Ok(if outcome == Outcome::Holds {
                    Answer::Holds
                } else {
                    Answer::NoMatch
                })
            }
        }
    }
}

fn measure(limit: u64, used: u64) -> Result<StructuralPhaseWork, Diagnostic> {
    if used > limit {
        return Err(evaluation("phase exceeded its available work"));
    }
    Ok(StructuralPhaseWork { limit, used })
}

fn evaluation(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Evaluation, message)
}

/// Run a structural check with independently verified negative evidence.
/// Retaining proof bytes is optional and does not select the evidence policy.
pub fn check_owned_verified(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
    retain_proof: bool,
) -> Result<VerifiedStructuralCheck, Diagnostic> {
    check_verified_formula(
        document,
        compile(document, scenario, property)?,
        work_limit,
        retain_proof,
    )
}

pub(crate) fn check_verified_formula(
    document: &Document,
    formula: StructuralFormula,
    work_limit: u64,
    retain_proof: bool,
) -> Result<VerifiedStructuralCheck, Diagnostic> {
    let mut check = Check {
        document,
        formula,
        retain_proof,
        result: VerifiedStructuralCheck {
            answer: Answer::Cutoff,
            instance: None,
            contradiction: None,
            cutoff: None,
            work_limit,
            target: None,
            facts: None,
            verification: None,
            proof_verification: None,
        },
    };
    check.result.answer = check.run()?;
    Ok(check.result)
}
