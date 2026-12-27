//! Owned check v1 transport. Keep legacy field names and decimal quantities.

use std::{fmt, io::Write};

use model_workbench::{Diagnostic, Instance};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};

use super::Request;
use crate::{output_error, result_json};

#[derive(Clone, Copy)]
pub(super) struct WorkUnits(pub(super) u64);

impl Serialize for WorkUnits {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

#[derive(Serialize)]
pub(super) struct PhaseWork {
    limit: WorkUnits,
    used: WorkUnits,
}

#[cfg(feature = "owned-structural-solver")]
impl From<model_workbench::satisfiability::StructuralPhaseWork> for PhaseWork {
    fn from(work: model_workbench::satisfiability::StructuralPhaseWork) -> Self {
        Self {
            limit: WorkUnits(work.limit),
            used: WorkUnits(work.used),
        }
    }
}

// A feature-disabled binary can publish a diagnostic but never a solver verdict.
#[cfg_attr(not(feature = "owned-structural-solver"), allow(dead_code))]
#[derive(Clone, Copy)]
pub(super) enum Verdict {
    InstanceFound,
    Violation,
    Holds,
    InstanceNotFound,
    NoAdmissibleConfiguration,
    Cutoff,
    LearnedStorageCutoff,
}

impl Serialize for Verdict {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InstanceFound => "instance_found",
            Self::Violation => "violation",
            Self::Holds => "holds",
            Self::InstanceNotFound => "instance_not_found",
            Self::NoAdmissibleConfiguration => "no_admissible_configuration",
            Self::Cutoff => "cutoff",
            Self::LearnedStorageCutoff => "learned_storage_cutoff",
        })
    }
}

#[cfg_attr(not(feature = "owned-structural-solver"), allow(dead_code))]
#[derive(Clone, Copy)]
pub(super) enum Basis {
    TypedTargetWitness,
    SolverUnsatAndTypedFactsWitness,
    SolverFactsUnsat,
    Incomplete,
    CheckedTargetProofAndTypedFactsWitness,
    CheckedFactsProof,
}

impl Serialize for Basis {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl fmt::Display for Basis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TypedTargetWitness => "typed_target_witness",
            Self::SolverUnsatAndTypedFactsWitness => "solver_unsat_and_typed_facts_witness",
            Self::SolverFactsUnsat => "solver_facts_unsat",
            Self::Incomplete => "incomplete",
            Self::CheckedTargetProofAndTypedFactsWitness => {
                "checked_target_proof_and_typed_facts_witness"
            }
            Self::CheckedFactsProof => "checked_facts_proof",
        })
    }
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum ProofPublication {
    Unavailable {
        work_limit: WorkUnits,
    },
    #[cfg(feature = "owned-structural-solver")]
    Saved {
        phase: model_workbench::satisfiability::StructuralProofPhase,
        sha256: String,
        work_limit: WorkUnits,
        search: PhaseWork,
        checker: PhaseWork,
    },
    #[cfg(feature = "owned-structural-solver")]
    Failed {
        phase: model_workbench::satisfiability::StructuralProofPhase,
        work_limit: WorkUnits,
        diagnostic: Value,
    },
}

impl ProofPublication {
    fn status(&self) -> &'static str {
        match self {
            Self::Unavailable { .. } => "unavailable",
            #[cfg(feature = "owned-structural-solver")]
            Self::Saved { .. } => "saved",
            #[cfg(feature = "owned-structural-solver")]
            Self::Failed { .. } => "failed",
        }
    }
}

#[derive(Serialize)]
pub(super) struct Report<'a> {
    schema: &'static str,
    engine: Value,
    pub(super) source_sha256: Option<String>,
    pub(super) model: Option<String>,
    scenario: &'a str,
    property: &'a str,
    pub(super) outcome: Option<Verdict>,
    pub(super) evidence_basis: Option<Basis>,
    pub(super) expected: Option<&'static str>,
    pub(super) judgement: Option<&'static str>,
    work_limit: WorkUnits,
    pub(super) target: Option<PhaseWork>,
    pub(super) facts: Option<PhaseWork>,
    pub(super) verification: Option<PhaseWork>,
    pub(super) instance: Option<Instance>,
    pub(super) diagnostic: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) proof: Option<ProofPublication>,
}

impl<'a> Report<'a> {
    pub(super) fn new(request: &'a Request, work_limit: u64) -> Self {
        Self {
            schema: "model-workbench/owned-structural-check/v1",
            engine: result_json::engine(),
            source_sha256: None,
            model: None,
            scenario: &request.scenario,
            property: &request.property,
            outcome: None,
            evidence_basis: None,
            expected: None,
            judgement: None,
            work_limit: WorkUnits(work_limit),
            target: None,
            facts: None,
            verification: None,
            instance: None,
            diagnostic: None,
            proof: request
                .proof_out
                .as_ref()
                .map(|_| ProofPublication::Unavailable {
                    work_limit: WorkUnits(
                        request
                            .proof_work_limit
                            .unwrap_or(model_workbench::DEFAULT_WORK_LIMIT),
                    ),
                }),
        }
    }

    pub(super) fn write(&self, out: &mut impl Write, json: bool) -> Result<(), Diagnostic> {
        if json {
            // Preserve the object ordering of the legacy v1 writer.
            let document =
                serde_json::to_value(self).map_err(|error| output_error(error.into()))?;
            writeln!(out, "{document}").map_err(output_error)?;
        } else if let (Some(verdict), Some(basis)) = (self.outcome, self.evidence_basis) {
            writeln!(out, "{verdict} ({basis})").map_err(output_error)?;
            if let Some(expected) = self.expected {
                writeln!(
                    out,
                    "expected {expected} ({})",
                    self.judgement.unwrap_or("unresolved")
                )
                .map_err(output_error)?;
            }
            if let Some(proof) = &self.proof {
                writeln!(out, "proof={}", proof.status()).map_err(output_error)?;
            }
            if let Some(instance) = &self.instance {
                writeln!(out, "configuration {}", json!(instance)).map_err(output_error)?;
            }
        }
        Ok(())
    }
}
