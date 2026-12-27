//! Legacy check result shared by check, batch, contrast, and fairness.

use model_workbench::{
    CheckReport, CheckStatistics, Coverage, CutoffProgress, ExecutionInfo, GenerationEngine,
    Instance, InvariantInstanceProgress, Judgement, Outcome, SelectionInfo, WorkUnits,
};
use serde::Serialize;

use crate::render;

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
enum Verdict {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    Cutoff,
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

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Progress {
    InvariantCutoff {
        completed_instances: WorkUnits,
        active: Option<ActiveProgress>,
    },
    TemporalCutoff {
        phase: &'static str,
        graph_complete: bool,
    },
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct ActiveProgress {
    initial_states_complete: bool,
    discovered: WorkUnits,
    predicate_checked: WorkUnits,
    fully_expanded: WorkUnits,
    waiting: WorkUnits,
    partial_source: Option<PartialSource>,
    recent_checked_layers: Vec<Layer>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct PartialSource {
    ordinal: WorkUnits,
    depth: WorkUnits,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct Layer {
    depth: WorkUnits,
    states: WorkUnits,
}

impl From<&InvariantInstanceProgress> for ActiveProgress {
    fn from(progress: &InvariantInstanceProgress) -> Self {
        Self {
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
}

impl From<&CutoffProgress> for Progress {
    fn from(progress: &CutoffProgress) -> Self {
        match progress {
            CutoffProgress::Invariant(snapshot) => Self::InvariantCutoff {
                completed_instances: WorkUnits(snapshot.completed_instances),
                active: snapshot.active.as_ref().map(ActiveProgress::from),
            },
            CutoffProgress::Temporal(phase) => Self::TemporalCutoff {
                phase: render::temporal_phase(*phase),
                graph_complete: phase.graph_complete(),
            },
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct CheckResult<'a> {
    selection: &'a SelectionInfo,
    verdict: Verdict,
    expectation: Option<Verdict>,
    judgement: Option<Judgement>,
    generation: GenerationEngine,
    coverage: Coverage,
    execution: ExecutionInfo,
    instance: Option<&'a Instance>,
    has_witness: bool,
    stats: CheckStatistics,
    progress: Option<Progress>,
}

#[cfg(test)]
mod schema;

pub(crate) fn report_json<'a>(
    report: &'a CheckReport,
    progress: Option<&CutoffProgress>,
) -> impl Serialize + 'a {
    CheckResult {
        selection: &report.selection,
        verdict: report.outcome.into(),
        expectation: report.expectation.map(|item| item.outcome().into()),
        judgement: report.judgement(),
        generation: report.engine,
        coverage: report.coverage,
        execution: report.execution,
        instance: report.instance.as_ref(),
        has_witness: report.witness.is_some(),
        stats: report.stats.into(),
        progress: progress.map(Progress::from),
    }
}

#[cfg(test)]
mod tests {
    use model_workbench::{
        CheckedLayer, ExpansionProgress, InvariantProgress, TemporalCutoffPhase,
    };
    use serde_json::{json, to_value};

    use super::*;

    #[test]
    fn legacy_verdict_words_match_the_contract_and_text() {
        for (outcome, expected) in [
            (Outcome::Holds, "holds"),
            (Outcome::Found, "found"),
            (Outcome::Violation, "violation"),
            (Outcome::Unreachable, "unreachable"),
            (Outcome::InstanceFound, "instance-found"),
            (Outcome::InstanceNotFound, "instance-not-found"),
            (Outcome::Cutoff, "cutoff"),
        ] {
            assert_eq!(to_value(Verdict::from(outcome)).unwrap(), expected);
            assert_eq!(render::verdict(outcome), expected);
        }
    }

    #[test]
    fn legacy_cutoff_progress_retains_shape_and_exact_counts() {
        let invariant = CutoffProgress::Invariant(InvariantProgress {
            completed_instances: u64::MAX,
            active: Some(InvariantInstanceProgress {
                initial_states_complete: true,
                discovered: (1 << 53) + 1,
                predicate_checked: (1 << 53) + 1,
                fully_expanded: 50,
                waiting: (1 << 53) - 50,
                partial_source: Some(ExpansionProgress {
                    ordinal: 50,
                    depth: 3,
                }),
                recent_checked_layers: vec![CheckedLayer {
                    depth: 3,
                    states: 47,
                }],
            }),
        });
        assert_eq!(
            to_value(Progress::from(&invariant)).unwrap(),
            json!({
                "kind": "invariant_cutoff",
                "completed_instances": "18446744073709551615",
                "active": {
                    "initial_states_complete": true,
                    "discovered": "9007199254740993",
                    "predicate_checked": "9007199254740993",
                    "fully_expanded": "50",
                    "waiting": "9007199254740942",
                    "partial_source": {"ordinal": "50", "depth": "3"},
                    "recent_checked_layers": [{"depth": "3", "states": "47"}],
                },
            })
        );
        let before_initialization = CutoffProgress::Invariant(InvariantProgress {
            completed_instances: 0,
            active: None,
        });
        assert_eq!(
            to_value(Progress::from(&before_initialization)).unwrap(),
            json!({
                "kind": "invariant_cutoff",
                "completed_instances": "0",
                "active": null,
            })
        );
        for (phase, label, graph_complete) in [
            (
                TemporalCutoffPhase::GraphConstruction,
                "graph-construction",
                false,
            ),
            (TemporalCutoffPhase::Witness, "witness", true),
        ] {
            assert_eq!(
                to_value(Progress::from(&CutoffProgress::Temporal(phase))).unwrap(),
                json!({
                    "kind": "temporal_cutoff",
                    "phase": label,
                    "graph_complete": graph_complete,
                })
            );
        }
    }
}
