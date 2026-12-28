//! Producer representation for a declared v2 check result.

use std::borrow::Cow;

use model_workbench_protocol::check::v2::{self as wire, Evidence, Verdict};
pub use model_workbench_protocol::check::v2::{CheckResultV2, CheckStatistics};

use crate::{
    Coverage, ExecutionInfo, ExecutionMode, Expectation, GenerationEngine, InitializationFallback,
    Judgement, Outcome, SolverCheckReport, SolverEngine, SolverEvidence, SolverMode,
    SolverSelection, SolverSelectionReason, SolverVerdict, Stats, WorkUnits,
};

#[cfg(feature = "owned-structural-solver")]
mod structural_sat;

impl<'a> From<&'a SolverCheckReport> for CheckResultV2<'a> {
    fn from(report: &'a SolverCheckReport) -> Self {
        let expectation = report.expectation();
        let verdict = report.verdict();
        Self {
            source_sha256: Cow::Borrowed(&report.source_sha256),
            selection: Cow::Borrowed(report.selection()),
            solver: report.solver.into(),
            verdict: verdict.into(),
            expectation: expectation.map(Into::into),
            judgement: match verdict {
                SolverVerdict::Query(outcome) => expectation.map(|item| item.judge(outcome).into()),
                SolverVerdict::NoAdmissibleConfiguration | SolverVerdict::Unsupported => None,
            },
            instance: report.instance().map(Cow::Borrowed),
            work_limit: WorkUnits(report.work_limit),
            evidence: Evidence::from(&report.evidence),
        }
    }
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

impl<'a> From<&'a SolverEvidence> for Evidence<'a> {
    fn from(evidence: &'a SolverEvidence) -> Self {
        match evidence {
            SolverEvidence::Exhaustive(report) => Self::Exhaustive {
                generation: report.engine.into(),
                coverage: report.coverage.into(),
                execution: wire::ExecutionInfo {
                    initialization_fallback: report
                        .initialization_fallback
                        .map(initialization_fallback),
                    ..report.execution.into()
                },
                stats: report.stats.into(),
                witness: report.witness.as_ref().map(Cow::Borrowed),
                lasso: report.lasso.as_ref().map(Cow::Borrowed),
            },
            SolverEvidence::ExhaustiveNoInstance(_) => Self::ExhaustiveNoInstance,
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::Owned(report) => Self::StructuralSat(report.as_ref().into()),
            #[cfg(feature = "owned-structural-solver")]
            SolverEvidence::VerifiedOwned(report) => Self::StructuralSat(report.as_ref().into()),
        }
    }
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

impl From<ExecutionInfo> for wire::ExecutionInfo {
    fn from(info: ExecutionInfo) -> Self {
        Self {
            mode: info.mode.into(),
            direct_initialization: info.direct_initialization,
            direct_actions: info.direct_actions,
            initialization_fallback: None,
        }
    }
}

fn initialization_fallback(fallback: InitializationFallback) -> wire::InitializationFallback {
    match fallback {
        InitializationFallback::RequestedEnumeration => {
            wire::InitializationFallback::RequestedEnumeration
        }
        InitializationFallback::UnprovenTotality => wire::InitializationFallback::UnprovenTotality,
        InitializationFallback::UncertifiedDefinitions => {
            wire::InitializationFallback::UncertifiedDefinitions
        }
    }
}

impl From<SolverSelection> for wire::SolverSelection {
    fn from(selection: SolverSelection) -> Self {
        Self {
            requested: selection.requested.map(Into::into),
            selected: selection.selected.into(),
            reason: selection.reason.into(),
        }
    }
}

impl From<ExecutionMode> for wire::ExecutionMode {
    fn from(value: ExecutionMode) -> Self {
        match value {
            ExecutionMode::Auto => Self::Auto,
            ExecutionMode::Enumerate => Self::Enumerate,
        }
    }
}

impl From<GenerationEngine> for wire::GenerationEngine {
    fn from(value: GenerationEngine) -> Self {
        match value {
            GenerationEngine::Generic => Self::Generic,
            GenerationEngine::Structured => Self::Structured,
            GenerationEngine::Pinned => Self::Pinned,
        }
    }
}

impl From<Coverage> for wire::Coverage {
    fn from(value: Coverage) -> Self {
        match value {
            Coverage::Labeled => Self::Labeled,
            Coverage::Representatives => Self::Representatives,
            Coverage::Projected => Self::Projected,
        }
    }
}

impl From<SolverMode> for wire::SolverMode {
    fn from(value: SolverMode) -> Self {
        match value {
            SolverMode::Auto => Self::Auto,
            SolverMode::Exhaustive => Self::Exhaustive,
            SolverMode::Owned => Self::Owned,
        }
    }
}

impl From<SolverEngine> for wire::SolverEngine {
    fn from(value: SolverEngine) -> Self {
        match value {
            SolverEngine::Exhaustive => Self::Exhaustive,
            SolverEngine::Owned => Self::Owned,
        }
    }
}

impl From<SolverSelectionReason> for wire::SolverSelectionReason {
    fn from(value: SolverSelectionReason) -> Self {
        match value {
            SolverSelectionReason::Default => Self::Default,
            SolverSelectionReason::Explicit => Self::Explicit,
            SolverSelectionReason::ExistingCheckOptions => Self::ExistingCheckOptions,
            SolverSelectionReason::PinnedConfiguration => Self::PinnedConfiguration,
            SolverSelectionReason::BehavioralQuery => Self::BehavioralQuery,
            SolverSelectionReason::TemporalQuery => Self::TemporalQuery,
            SolverSelectionReason::SolverUnavailable => Self::SolverUnavailable,
            SolverSelectionReason::SmallSearchSpace => Self::SmallSearchSpace,
            SolverSelectionReason::UnsupportedExpression => Self::UnsupportedExpression,
            SolverSelectionReason::CompilationBounds => Self::CompilationBounds,
            SolverSelectionReason::SupportedStructuralQuery => Self::SupportedStructuralQuery,
        }
    }
}

impl From<Expectation> for wire::Expectation {
    fn from(value: Expectation) -> Self {
        match value {
            Expectation::Holds => Self::Holds,
            Expectation::Violation => Self::Violation,
            Expectation::Found => Self::Found,
            Expectation::Unreachable => Self::Unreachable,
            Expectation::InstanceFound => Self::InstanceFound,
            Expectation::InstanceNotFound => Self::InstanceNotFound,
        }
    }
}

impl From<Judgement> for wire::Judgement {
    fn from(value: Judgement) -> Self {
        match value {
            Judgement::Met => Self::Met,
            Judgement::Unmet => Self::Unmet,
            Judgement::Unresolved => Self::Unresolved,
        }
    }
}
