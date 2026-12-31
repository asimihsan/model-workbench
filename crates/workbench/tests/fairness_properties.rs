//! Compare the temporal source API with an independent finite support oracle.

use model_workbench::{
    CheckReport, FairnessKind, Outcome, ReplayFairness, ReplayFairnessPosition,
    ReplayFairnessReason, ReplayOptions, STUTTER_ACTION, State, Value, Witness, check,
    encode_trace, prepare, replay, replay_with_fairness, replay_with_fairness_transitions,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

#[derive(Clone, Copy, Debug)]
enum Fair {
    Off,
    Weak,
    Strong,
}

impl Fair {
    fn directive(self, action: &str) -> String {
        match self {
            Self::Off => String::new(),
            Self::Weak => format!("assume weak_fair({action}())"),
            Self::Strong => format!("assume strong_fair({action}())"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Graph {
    n: usize,
    labels: [u16; 2],
    fairness: [Fair; 2],
    starts: u8,
    triggers: u8,
    replies: u8,
}

fn edge(from: usize, to: usize) -> u16 {
    1 << (3 * from + to)
}

impl Graph {
    fn vertices(self) -> u8 {
        (1 << self.n) - 1
    }
    fn full(self) -> u16 {
        let stutter = (0..self.n).fold(0, |mask, v| mask | edge(v, v));
        self.labels[0] | self.labels[1] | stutter
    }

    fn closure(self, seeds: u8, edges: u16, allowed: u8) -> u8 {
        let mut reached = seeds & allowed;
        loop {
            let mut next = reached;
            for from in 0..self.n {
                if reached & (1 << from) != 0 {
                    for to in 0..self.n {
                        if edges & edge(from, to) != 0 {
                            next |= allowed & (1 << to);
                        }
                    }
                }
            }
            if next == reached {
                return reached;
            }
            reached = next;
        }
    }

    fn fair(self, vertices: u8, traversed: u16) -> bool {
        let changing = !(edge(0, 0) | edge(1, 1) | edge(2, 2));
        self.labels
            .into_iter()
            .zip(self.fairness)
            .all(|(label, mode)| {
                let enabled = (0..self.n)
                    .filter(|&v| vertices & (1 << v) != 0)
                    .map(|v| (0..self.n).any(|to| to != v && label & edge(v, to) != 0))
                    .collect::<Vec<_>>();
                let occurred = traversed & label & changing != 0;
                match mode {
                    Fair::Off => true,
                    Fair::Weak => occurred || enabled.iter().any(|enabled| !enabled),
                    Fair::Strong => occurred || enabled.iter().all(|enabled| !enabled),
                }
            })
    }

    fn bad_loop_exists(self) -> bool {
        let reachable = self.closure(self.starts, self.full(), self.vertices());
        let suffix = self.closure(
            reachable & self.triggers,
            self.full(),
            self.vertices() & !self.replies,
        );
        let mut allowed_edges = 0;
        for from in 0..self.n {
            for to in 0..self.n {
                if suffix & (1 << from) != 0 && suffix & (1 << to) != 0 {
                    allowed_edges |= edge(from, to) & self.full();
                }
            }
        }
        let mut subset = allowed_edges;
        while subset != 0 {
            let mut support = 0;
            for from in 0..self.n {
                for to in 0..self.n {
                    if subset & edge(from, to) != 0 {
                        support |= (1 << from) | (1 << to);
                    }
                }
            }
            if (0..self.n).all(|v| {
                support & (1 << v) == 0 || self.closure(1 << v, subset, support) == support
            }) && self.fair(support, subset)
            {
                return true;
            }
            subset = (subset - 1) & allowed_edges;
        }
        false
    }

    fn source(self) -> String {
        let names = |mask| {
            (0..self.n)
                .filter(|&v| mask & (1u8 << v) != 0)
                .map(|v| format!("n{v}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let relation = |mask| {
            (0..self.n)
                .flat_map(|a| (0..self.n).map(move |b| (a, b)))
                .filter(|&(a, b)| mask & edge(a, b) != 0)
                .map(|(a, b)| format!("(n{a}, n{b})"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "model Graph {{
            sig Node
            const starts: Set<Node> const triggers: Set<Node> const replies: Set<Node>
            const leftEdges: Rel<Node, Node> const rightEdges: Rel<Node, Node>
            var at: Node
            init {{ at in starts }}
            action left() where {{ (at, at') in leftEdges }}
            action right() where {{ (at, at') in rightEdges }}
            temporal Live = always((at in triggers) implies eventually(at in replies))
            scenario S {{
                scope Node = {{{}}}
                bind starts = {{{}}} bind triggers = {{{}}} bind replies = {{{}}}
                bind leftEdges = {{{}}} bind rightEdges = {{{}}}
                {} {}
            }}
            check Live in S
        }}",
            names(self.vertices()),
            names(self.starts),
            names(self.triggers),
            names(self.replies),
            relation(self.labels[0]),
            relation(self.labels[1]),
            self.fairness[0].directive("left"),
            self.fairness[1].directive("right")
        )
    }

    fn validate_explanation(
        self,
        witness: &Witness,
        start: usize,
        report: &ReplayFairness,
        disabling_edges: &[model_workbench::ReplayDisablingEdges],
    ) {
        let states = std::iter::once(ordinal(&witness.initial))
            .chain(witness.steps.iter().map(|step| ordinal(&step.destination)))
            .collect::<Vec<_>>();
        assert_eq!(report.loop_start, start);
        assert_eq!(report.loop_positions, witness.steps.len() - start);
        assert_eq!(report.shown_positions, report.loop_positions);
        let assumptions = self
            .fairness
            .iter()
            .enumerate()
            .filter(|(_, grade)| !matches!(grade, Fair::Off));
        assert_eq!(report.grounded_rules, assumptions.clone().count());
        assert_eq!(report.rules.len(), report.grounded_rules);
        assert_eq!(disabling_edges.len(), report.grounded_rules);
        for (rule, ((label, grade), row)) in assumptions.zip(&report.rules).enumerate() {
            assert_eq!(row.rule, rule);
            assert_eq!(row.action, ["left", "right"][label]);
            assert!(row.arguments.is_empty());
            let kind = match grade {
                Fair::Off => unreachable!(),
                Fair::Weak => FairnessKind::Weak,
                Fair::Strong => FairnessKind::Strong,
            };
            assert_eq!(row.kind, kind);
            let positions = states[start..]
                .windows(2)
                .map(|pair| {
                    let (from, to) = (pair[0], pair[1]);
                    let labelled = self.labels[label];
                    ReplayFairnessPosition {
                        enabled: (0..self.n).any(|v| from != v && labelled & edge(from, v) != 0),
                        satisfies: from != to && labelled & edge(from, to) != 0,
                    }
                })
                .collect::<Vec<_>>();
            assert_eq!(row.positions, positions);
            let disabling = (0..positions.len())
                .filter(|&i| positions[i].enabled && !positions[(i + 1) % positions.len()].enabled)
                .map(|i| start + i)
                .collect::<Vec<_>>();
            assert_eq!(disabling_edges[rule].count, disabling.len());
            assert_eq!(disabling_edges[rule].sources, disabling);
            let enabled = positions.iter().filter(|p| p.enabled).count();
            let satisfied = positions.iter().filter(|p| p.satisfies).count();
            assert_eq!(row.enabled_count, enabled);
            assert_eq!(row.satisfied_count, satisfied);
            let reason = if satisfied > 0 {
                ReplayFairnessReason::SatisfyingStatePair
            } else {
                match kind {
                    FairnessKind::Weak => {
                        assert!(enabled < positions.len());
                        ReplayFairnessReason::WeakNotContinuouslyEnabled
                    }
                    FairnessKind::Strong => {
                        assert_eq!(enabled, 0);
                        ReplayFairnessReason::StrongNeverEnabledInLoop
                    }
                }
            };
            assert_eq!(row.reason, reason);
        }
    }

    fn validate_witness(self, report: &CheckReport) {
        let witness = report.witness.as_ref().unwrap();
        let lasso = report.lasso.as_ref().unwrap();
        let mut states = vec![ordinal(&witness.initial)];
        let mut traversed = 0;
        assert_ne!(self.starts & (1 << states[0]), 0);
        for (index, step) in witness.steps.iter().enumerate() {
            let from = states[index];
            let to = ordinal(&step.destination);
            let pair = edge(from, to);
            assert!(step.arguments.is_empty());
            match step.action.as_str() {
                STUTTER_ACTION => assert_eq!(from, to),
                "left" => assert_ne!(self.labels[0] & pair, 0),
                "right" => assert_ne!(self.labels[1] & pair, 0),
                other => panic!("unknown witness step {other}"),
            }
            if index >= lasso.loop_start as usize {
                traversed |= pair;
            }
            states.push(to);
        }
        let trigger = lasso.trigger as usize;
        let loop_start = lasso.loop_start as usize;
        assert!(trigger <= loop_start && loop_start < witness.steps.len());
        assert_eq!(states[loop_start], *states.last().unwrap());
        assert_ne!(self.triggers & (1 << states[trigger]), 0);
        assert!(
            states[trigger..]
                .iter()
                .all(|v| self.replies & (1 << v) == 0)
        );
        let support = states[loop_start..].iter().fold(0, |set, v| set | (1 << v));
        assert!(self.fair(support, traversed));
    }
}

fn ordinal(state: &State) -> usize {
    let Value::Atom(atom) = &state[0].value else {
        panic!("expected Node atom")
    };
    atom.name.strip_prefix('n').unwrap().parse().unwrap()
}

fn check_graph(graph: Graph) -> CheckReport {
    let source = graph.source();
    let document = prepare(&source).unwrap();
    let report =
        check(&document, "S", "Live", None).unwrap_or_else(|error| panic!("{graph:?}: {error}"));
    assert_eq!(
        report.stats.states,
        u64::from(
            graph
                .closure(graph.starts, graph.full(), graph.vertices())
                .count_ones()
        )
    );
    if graph.bad_loop_exists() {
        assert_eq!(report.outcome, Outcome::Violation, "{graph:?}");
        graph.validate_witness(&report);
        let bytes = encode_trace(&report).unwrap();
        let replayed = replay(&document, &bytes, None).unwrap();
        let replay_work = replayed.work;
        assert_eq!(Some(replayed.witness), report.witness);
        assert_eq!(replayed.lasso, report.lasso);
        let options = |work_limit| ReplayOptions {
            work_limit: Some(work_limit),
            ..Default::default()
        };
        let transitions =
            replay_with_fairness_transitions(&document, &bytes, &options(replay_work)).unwrap();
        let input = serde_json::json!({
            "operation":"replay", "source":source, "trace":std::str::from_utf8(&bytes).unwrap(),
            "explain_fairness":true, "work_limit":replay_work.to_string()
        });
        let response: serde_json::Value =
            serde_json::from_str(&model_workbench::wire::execute_json(&input.to_string())).unwrap();
        let rows = response["report"]["disabling_edges"]["rules"]
            .as_array()
            .unwrap();
        assert_eq!(rows.len(), transitions.disabling_edges.len());
        for (actual, expected) in rows.iter().zip(&transitions.disabling_edges) {
            assert_eq!(actual["count"], expected.count);
            assert_eq!(actual["sources"], serde_json::json!(expected.sources));
        }
        // Both generated actions are relations. Every retained fall in the
        // independent graph oracle must therefore have no changing successor.
        let mut guarded = input.clone();
        guarded["guard_work_limit"] = serde_json::json!("1000000");
        let mut diagnosed: serde_json::Value =
            serde_json::from_str(&model_workbench::wire::execute_json(&guarded.to_string()))
                .unwrap();
        let raw = diagnosed["report"]
            .as_object_mut()
            .unwrap()
            .remove("guards")
            .unwrap();
        assert_eq!(diagnosed, response);
        assert_eq!(raw["exhausted"], false);
        let expected:Vec<_>=transitions.disabling_edges.iter().enumerate().flat_map(|(rule,row)|row.sources.iter().map(move |source|serde_json::json!({"rule":rule,"source":source,"evidence":{"status":"relation_without_changing_successor"}}))).collect();
        assert_eq!(raw["edges"], serde_json::json!(expected));
        let observed = transitions.replay;
        assert_eq!(
            observed.fairness,
            replay_with_fairness(&document, &bytes, &options(replay_work))
                .unwrap()
                .fairness,
        );
        assert_eq!(observed.report.work, replay_work);
        assert_eq!(observed.report.lasso, report.lasso);
        assert_eq!(Some(&observed.report.witness), report.witness.as_ref());
        graph.validate_explanation(
            &observed.report.witness,
            observed.report.lasso.as_ref().unwrap().loop_start as usize,
            &observed.fairness.unwrap(),
            &transitions.disabling_edges,
        );
        let cutoff = replay_work - 1;
        assert_eq!(
            replay_with_fairness_transitions(&document, &bytes, &options(cutoff)).unwrap_err(),
            replay(&document, &bytes, Some(cutoff)).unwrap_err(),
        );
    } else {
        assert_eq!(report.outcome, Outcome::Holds, "{graph:?}");
        assert!(report.witness.is_none());
    }
    report
}

fn mode(value: u8) -> Fair {
    [Fair::Off, Fair::Weak, Fair::Strong][usize::from(value)]
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn temporal_search_matches_independent_support_enumeration(
        n in 1usize..=3,
        labels in proptest::array::uniform2(0u16..512),
        fairness in proptest::array::uniform2(0u8..3),
        starts in 1u8..8,
        triggers in 0u8..8,
        replies in 0u8..8,
    ) {
        let vertices = (1 << n) - 1;
        let valid_edges = (0..n).flat_map(|a| (0..n).map(move |b| edge(a,b))).fold(0, |mask, pair| mask | pair);
        check_graph(Graph {
            n, labels: labels.map(|label| label & valid_edges), fairness: fairness.map(mode),
            starts: (starts & vertices).max(1), triggers: triggers & vertices, replies: replies & vertices,
        });
    }
}

#[test]
fn fairness_pruning_preserves_the_finite_prefix_and_supports_multi_cycle_loops() {
    let prefix = check_graph(Graph {
        n: 3,
        labels: [edge(0, 2), edge(0, 1) | edge(1, 0)],
        fairness: [Fair::Strong, Fair::Off],
        starts: 1,
        triggers: 1,
        replies: 4,
    });
    let lasso = prefix.lasso.unwrap();
    assert_eq!(lasso.trigger, 0);
    assert!(lasso.loop_start > 0);

    let figure_eight = check_graph(Graph {
        n: 3,
        labels: [edge(0, 1) | edge(1, 0), edge(0, 2) | edge(2, 0)],
        fairness: [Fair::Strong; 2],
        starts: 1,
        triggers: 1,
        replies: 0,
    });
    assert!(figure_eight.witness.unwrap().steps.len() >= 4);
}

#[test]
fn a_named_self_loop_does_not_discharge_a_state_changing_obligation() {
    let report = check_graph(Graph {
        n: 2,
        labels: [edge(0, 0) | edge(0, 1), 0],
        fairness: [Fair::Strong, Fair::Off],
        starts: 1,
        triggers: 1,
        replies: 2,
    });
    assert_eq!(report.outcome, Outcome::Holds);
}

#[test]
fn starvation_with_no_enabled_obligation_needs_only_one_stutter_step() {
    for fairness in [Fair::Off, Fair::Weak, Fair::Strong] {
        let report = check_graph(Graph {
            n: 3,
            labels: [edge(0, 1) | edge(1, 2) | edge(2, 0), 0],
            fairness: [Fair::Off, fairness],
            starts: 1,
            triggers: 1,
            replies: 0,
        });
        let lasso = report.lasso.unwrap();
        let witness = report.witness.unwrap();
        assert_eq!(witness.steps.len() - lasso.loop_start as usize, 1);
        assert_eq!(witness.steps.last().unwrap().action, STUTTER_ACTION);
    }
}
