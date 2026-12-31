//! Compatibility checks against the shared version 1 payload.
pub(crate) use model_workbench::wire::legacy_result as report_json;

#[cfg(test)]
use model_workbench_protocol::check::v1::CheckResult;
#[cfg(test)]
mod schema;

#[cfg(test)]
mod tests {
    use model_workbench::{
        CheckedLayer, ExpansionProgress, InvariantProgress, TemporalCutoffPhase,
    };
    use serde_json::{json, to_value};

    use crate::render;
    use model_workbench::{CutoffProgress, InvariantInstanceProgress, Outcome};
    use model_workbench_protocol::check::v1::{Progress, Verdict};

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
