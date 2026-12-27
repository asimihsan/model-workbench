//! Producer representation for a declared v2 check result.

use serde::Serialize;

use crate::{
    Coverage, ExecutionInfo, Expectation, GenerationEngine, Instance, Judgement, Lasso, Outcome,
    SelectionInfo, SolverCheckReport, SolverEvidence, SolverSelection, SolverVerdict, Stats,
    Witness, WorkUnits,
};

#[cfg(feature = "owned-structural-solver")]
mod structural_sat;

/// Portable result of a completed or interrupted check. This type serializes a
/// report and does not verify evidence received from another process.
#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct CheckResultV2<'a> {
    source_sha256: &'a str,
    selection: &'a SelectionInfo,
    solver: SolverSelection,
    verdict: Verdict,
    expectation: Option<Expectation>,
    judgement: Option<Judgement>,
    instance: Option<&'a Instance>,
    work_limit: WorkUnits,
    evidence: Evidence<'a>,
}

impl<'a> From<&'a SolverCheckReport> for CheckResultV2<'a> {
    fn from(report: &'a SolverCheckReport) -> Self {
        let expectation = report.expectation();
        let verdict = report.verdict();
        Self {
            source_sha256: &report.source_sha256,
            selection: report.selection(),
            solver: report.solver,
            verdict: verdict.into(),
            expectation,
            judgement: match verdict {
                SolverVerdict::Query(outcome) => expectation.map(|item| item.judge(outcome)),
                SolverVerdict::NoAdmissibleConfiguration | SolverVerdict::Unsupported => None,
            },
            instance: report.instance(),
            work_limit: WorkUnits(report.work_limit),
            evidence: Evidence::from(&report.evidence),
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum Verdict {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    NoAdmissibleConfiguration,
    Cutoff,
    Unsupported,
}

impl From<SolverVerdict> for Verdict {
    fn from(verdict: SolverVerdict) -> Self {
        match verdict {
            SolverVerdict::Query(Outcome::Holds) => Self::Holds,
            SolverVerdict::Query(Outcome::Found) => Self::Found,
            SolverVerdict::Query(Outcome::Violation) => Self::Violation,
            SolverVerdict::Query(Outcome::Unreachable) => Self::Unreachable,
            SolverVerdict::Query(Outcome::InstanceFound) => Self::InstanceFound,
            SolverVerdict::Query(Outcome::InstanceNotFound) => Self::InstanceNotFound,
            SolverVerdict::Query(Outcome::Cutoff) => Self::Cutoff,
            SolverVerdict::NoAdmissibleConfiguration => Self::NoAdmissibleConfiguration,
            SolverVerdict::Unsupported => Self::Unsupported,
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Evidence<'a> {
    Exhaustive {
        generation: GenerationEngine,
        coverage: Coverage,
        execution: ExecutionInfo,
        stats: CheckStatistics,
        witness: Option<&'a Witness>,
        lasso: Option<&'a Lasso>,
    },
    ExhaustiveNoInstance,
    #[cfg(feature = "owned-structural-solver")]
    StructuralSat(structural_sat::StructuralSat),
}

impl<'a> From<&'a SolverEvidence> for Evidence<'a> {
    fn from(evidence: &'a SolverEvidence) -> Self {
        match evidence {
            SolverEvidence::Exhaustive(report) => Self::Exhaustive {
                generation: report.engine,
                coverage: report.coverage,
                execution: report.execution,
                stats: report.stats.into(),
                witness: report.witness.as_ref(),
                lasso: report.lasso.as_ref(),
            },
            SolverEvidence::ExhaustiveNoInstance(_) => Self::ExhaustiveNoInstance,
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::Owned(report) => Self::StructuralSat(report.as_ref().into()),
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::VerifiedOwned(report) => Self::StructuralSat(report.as_ref().into()),
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct CheckStatistics {
    work: WorkUnits,
    structural_work: WorkUnits,
    transition_work: WorkUnits,
    candidates_started: WorkUnits,
    admissible_instances: WorkUnits,
    states: WorkUnits,
    named_edges: WorkUnits,
}

impl From<Stats> for CheckStatistics {
    fn from(stats: Stats) -> Self {
        Self {
            work: WorkUnits(stats.work),
            structural_work: WorkUnits(stats.structural_work),
            transition_work: WorkUnits(stats.transition_work),
            candidates_started: WorkUnits(stats.candidates_started),
            admissible_instances: WorkUnits(stats.admissible_instances),
            states: WorkUnits(stats.states),
            named_edges: WorkUnits(stats.named_edges),
        }
    }
}
