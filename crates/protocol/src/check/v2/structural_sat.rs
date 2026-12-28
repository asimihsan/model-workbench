use serde::{Deserialize, Serialize};

use crate::WorkUnits;

/// Work contract in which each phase receives the unspent request allowance.
pub const VERIFIED_STRUCTURAL_WORK_VERSION: u32 = 1;

/// Formula phase to which the proof applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum StructuralProofPhase {
    Target,
    Facts,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct StructuralSat {
    pub basis: Basis,
    pub work: Work,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Basis {
    TypedTargetWitness,
    ReportedContradiction { phase: StructuralProofPhase },
    CheckedContradiction { phase: StructuralProofPhase },
    Incomplete { reason: Stop },
    Unsupported,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum Stop {
    Search { phase: StructuralProofPhase },
    TypedVerification,
    ProofRecording { phase: StructuralProofPhase },
    ProofChecking { phase: StructuralProofPhase },
    LearnedStorage { phase: Option<StructuralProofPhase> },
    UnspecifiedLimit,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Work {
    pub budget: Budget,
    pub target: Option<PhaseWork>,
    pub facts: Option<PhaseWork>,
    pub typed_verification: Option<PhaseWork>,
    pub proof_verification: Option<PhaseWork>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Budget {
    LegacySplit,
    Verified { version: u32, used: WorkUnits },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct PhaseWork {
    pub limit: WorkUnits,
    pub used: WorkUnits,
}
