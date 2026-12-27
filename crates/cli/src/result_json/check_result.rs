//! Legacy check result shared by check, batch, contrast, and fairness.

use model_workbench::{
    Binding, CheckReport, Coverage, CutoffProgress, ExecutionInfo, GenerationEngine, Instance,
    InvariantInstanceProgress, Outcome, Scope,
};
use serde::{Serialize, Serializer};

use crate::render;

/// Counts travel as decimal strings so JavaScript readers retain all 64 bits.
#[derive(Clone, Copy)]
pub(crate) struct WorkUnits(pub(crate) u64);

impl Serialize for WorkUnits {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

#[derive(Serialize)]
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
struct Selection<'a> {
    model: &'a str,
    scenario: &'a str,
    property: &'a str,
    scope: &'a Scope,
    bindings: &'a [Binding],
}

#[derive(Serialize)]
struct Statistics {
    work: WorkUnits,
    structural_work: WorkUnits,
    transition_work: WorkUnits,
    candidates_started: WorkUnits,
    admissible_instances: WorkUnits,
    states: WorkUnits,
    named_edges: WorkUnits,
}

#[derive(Serialize)]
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
struct PartialSource {
    ordinal: WorkUnits,
    depth: WorkUnits,
}

#[derive(Serialize)]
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
struct CheckResult<'a> {
    selection: Selection<'a>,
    verdict: Verdict,
    expectation: Option<Verdict>,
    judgement: Option<&'static str>,
    generation: GenerationEngine,
    coverage: Coverage,
    execution: ExecutionInfo,
    instance: Option<&'a Instance>,
    has_witness: bool,
    stats: Statistics,
    progress: Option<Progress>,
}

pub(crate) fn report_json<'a>(
    report: &'a CheckReport,
    progress: Option<&CutoffProgress>,
) -> impl Serialize + 'a {
    let selection = &report.selection;
    let stats = report.stats;
    CheckResult {
        selection: Selection {
            model: &selection.model,
            scenario: &selection.scenario,
            property: &selection.property,
            scope: &selection.scope,
            bindings: &selection.bindings,
        },
        verdict: report.outcome.into(),
        expectation: report.expectation.map(|item| item.outcome().into()),
        judgement: report.judgement().map(render::judgement),
        generation: report.engine,
        coverage: report.coverage,
        execution: report.execution,
        instance: report.instance.as_ref(),
        has_witness: report.witness.is_some(),
        stats: Statistics {
            work: WorkUnits(stats.work),
            structural_work: WorkUnits(stats.structural_work),
            transition_work: WorkUnits(stats.transition_work),
            candidates_started: WorkUnits(stats.candidates_started),
            admissible_instances: WorkUnits(stats.admissible_instances),
            states: WorkUnits(stats.states),
            named_edges: WorkUnits(stats.named_edges),
        },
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
