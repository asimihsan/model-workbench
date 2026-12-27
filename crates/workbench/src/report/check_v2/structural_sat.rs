use serde::Serialize;

use crate::satisfiability::{
    OwnedStructuralAnswer as Answer, StructuralPhaseWork, StructuralProofPhase as Phase,
    VERIFIED_STRUCTURAL_WORK_VERSION, VerifiedStructuralCutoff,
};
use crate::{OwnedCheckReport, VerifiedOwnedReport, WorkUnits};

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub(super) struct StructuralSat {
    basis: Basis,
    work: Work,
}

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Basis {
    TypedTargetWitness,
    ReportedContradiction { phase: Phase },
    CheckedContradiction { phase: Phase },
    Incomplete { reason: Stop },
    Unsupported,
}

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "stage", rename_all = "snake_case")]
enum Stop {
    Search { phase: Phase },
    TypedVerification,
    ProofRecording { phase: Phase },
    ProofChecking { phase: Phase },
    LearnedStorage { phase: Option<Phase> },
    UnspecifiedLimit,
}

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
struct Work {
    budget: Budget,
    target: Option<PhaseWork>,
    facts: Option<PhaseWork>,
    typed_verification: Option<PhaseWork>,
    proof_verification: Option<PhaseWork>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Budget {
    LegacySplit,
    Verified { version: u32, used: WorkUnits },
}

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
struct PhaseWork {
    limit: WorkUnits,
    used: WorkUnits,
}

impl From<StructuralPhaseWork> for PhaseWork {
    fn from(work: StructuralPhaseWork) -> Self {
        Self {
            limit: WorkUnits(work.limit),
            used: WorkUnits(work.used),
        }
    }
}

impl From<&OwnedCheckReport> for StructuralSat {
    fn from(report: &OwnedCheckReport) -> Self {
        let evidence = &report.evidence;
        let basis = match &report.answer {
            Answer::Match { .. } | Answer::Violation { .. } => Basis::TypedTargetWitness,
            Answer::Holds | Answer::NoMatch => Basis::ReportedContradiction {
                phase: Phase::Target,
            },
            Answer::NoAdmissibleConfiguration => Basis::ReportedContradiction {
                phase: Phase::Facts,
            },
            Answer::Cutoff => Basis::Incomplete {
                reason: Stop::UnspecifiedLimit,
            },
            Answer::LearnedStorageCutoff => Basis::Incomplete {
                reason: Stop::LearnedStorage { phase: None },
            },
            Answer::Unsupported => Basis::Unsupported,
        };
        Self {
            basis,
            work: Work {
                budget: Budget::LegacySplit,
                target: evidence.target.map(PhaseWork::from),
                facts: evidence.facts.map(PhaseWork::from),
                typed_verification: evidence.verification.map(PhaseWork::from),
                proof_verification: None,
            },
        }
    }
}

impl From<&VerifiedOwnedReport> for StructuralSat {
    fn from(report: &VerifiedOwnedReport) -> Self {
        let evidence = &report.evidence;
        // The owned runner emits a contradiction only after checking it.
        // A metered cutoff can leave a verified facts witness, but never
        // upgrades that witness to proof of target absence.
        let basis = if let Some(cutoff) = evidence.cutoff {
            Basis::Incomplete {
                reason: verified_stop(cutoff, &evidence.answer),
            }
        } else if let Some(proof) = &evidence.contradiction {
            Basis::CheckedContradiction { phase: proof.phase }
        } else {
            match evidence.answer {
                Answer::Match { .. } | Answer::Violation { .. } => Basis::TypedTargetWitness,
                Answer::Holds | Answer::NoMatch => Basis::ReportedContradiction {
                    phase: Phase::Target,
                },
                Answer::NoAdmissibleConfiguration => Basis::ReportedContradiction {
                    phase: Phase::Facts,
                },
                Answer::Unsupported => Basis::Unsupported,
                Answer::Cutoff => Basis::Incomplete {
                    reason: Stop::UnspecifiedLimit,
                },
                Answer::LearnedStorageCutoff => Basis::Incomplete {
                    reason: Stop::LearnedStorage { phase: None },
                },
            }
        };
        Self {
            basis,
            work: Work {
                budget: Budget::Verified {
                    version: VERIFIED_STRUCTURAL_WORK_VERSION,
                    used: WorkUnits(evidence.work_used()),
                },
                target: evidence.target.map(PhaseWork::from),
                facts: evidence.facts.map(PhaseWork::from),
                typed_verification: evidence.verification.map(PhaseWork::from),
                proof_verification: evidence.proof_verification.map(PhaseWork::from),
            },
        }
    }
}

fn verified_stop(cutoff: VerifiedStructuralCutoff, answer: &Answer) -> Stop {
    match cutoff {
        VerifiedStructuralCutoff::Search(phase) if *answer == Answer::LearnedStorageCutoff => {
            Stop::LearnedStorage { phase: Some(phase) }
        }
        VerifiedStructuralCutoff::Search(phase) => Stop::Search { phase },
        VerifiedStructuralCutoff::TypedVerification => Stop::TypedVerification,
        VerifiedStructuralCutoff::ProofRecording(phase) => Stop::ProofRecording { phase },
        VerifiedStructuralCutoff::ProofChecking(phase) => Stop::ProofChecking { phase },
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;

    #[test]
    fn learned_storage_preserves_the_search_phase() {
        let cutoff = VerifiedStructuralCutoff::Search(Phase::Facts);
        assert_eq!(
            to_value(verified_stop(cutoff, &Answer::LearnedStorageCutoff)).unwrap(),
            json!({"stage": "learned_storage", "phase": "facts"})
        );
        assert_eq!(
            to_value(verified_stop(cutoff, &Answer::Cutoff)).unwrap(),
            json!({"stage": "search", "phase": "facts"})
        );
    }
}
