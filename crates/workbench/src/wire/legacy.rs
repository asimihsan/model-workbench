//! Translate an engine result into the portable legacy payload.
use crate::{CheckReport, CutoffProgress, InvariantInstanceProgress, Outcome, WorkUnits};
use model_workbench_protocol::check::v1::*;
use std::borrow::Cow;

/// Legacy spelling shared by text and JSON cutoff diagnostics.
pub fn temporal_phase(phase: crate::TemporalCutoffPhase) -> &'static str {
    use crate::TemporalCutoffPhase;
    match phase {
        TemporalCutoffPhase::GraphConstruction => "graph-construction",
        TemporalCutoffPhase::Fairness => "fairness",
        TemporalCutoffPhase::ResponseScan => "response-scan",
        TemporalCutoffPhase::SuffixReachability => "suffix-reachability",
        TemporalCutoffPhase::FairScc => "fair-scc",
        TemporalCutoffPhase::Witness => "witness",
    }
}

impl From<Outcome> for Verdict {
    fn from(value: Outcome) -> Self {
        match value {
            Outcome::Holds => Self::Holds,
            Outcome::Found => Self::Found,
            Outcome::Violation => Self::Violation,
            Outcome::Unreachable => Self::Unreachable,
            Outcome::InstanceFound => Self::InstanceFound,
            Outcome::InstanceNotFound => Self::InstanceNotFound,
            Outcome::Cutoff => Self::Cutoff,
        }
    }
}

fn active_progress(progress: &InvariantInstanceProgress) -> ActiveProgress {
    ActiveProgress {
        initial_states_complete: progress.initial_states_complete,
        discovered: WorkUnits(progress.discovered),
        predicate_checked: WorkUnits(progress.predicate_checked),
        fully_expanded: WorkUnits(progress.fully_expanded),
        waiting: WorkUnits(progress.waiting),
        partial_source: progress.partial_source.map(|source| PartialSource {
            ordinal: WorkUnits(source.ordinal),
            depth: WorkUnits(source.depth),
        }),
        recent_checked_layers: progress
            .recent_checked_layers
            .iter()
            .map(|layer| Layer {
                depth: WorkUnits(layer.depth),
                states: WorkUnits(layer.states),
            })
            .collect(),
    }
}

impl From<&CutoffProgress> for Progress {
    fn from(progress: &CutoffProgress) -> Self {
        match progress {
            CutoffProgress::Invariant(snapshot) => Self::InvariantCutoff {
                completed_instances: WorkUnits(snapshot.completed_instances),
                active: snapshot.active.as_ref().map(active_progress),
            },
            CutoffProgress::Temporal(phase) => Self::TemporalCutoff {
                phase: temporal_phase(*phase).into(),
                graph_complete: phase.graph_complete(),
            },
        }
    }
}

/// Borrow the selected scope and configuration for a version 1 result.
pub fn legacy_result<'a>(
    report: &'a CheckReport,
    progress: Option<&CutoffProgress>,
) -> CheckResult<'a> {
    CheckResult {
        selection: Cow::Borrowed(&report.selection),
        verdict: report.outcome.into(),
        expectation: report.expectation.map(|item| item.outcome().into()),
        judgement: report.judgement().map(Into::into),
        generation: report.engine.into(),
        coverage: report.coverage.into(),
        execution: ExecutionInfo {
            mode: report.execution.mode.into(),
            direct_initialization: report.execution.direct_initialization,
            direct_actions: report.execution.direct_actions,
        },
        instance: report.instance.as_ref().map(Cow::Borrowed),
        has_witness: report.witness.is_some(),
        stats: report.stats.into(),
        progress: progress.map(Progress::from),
    }
}
