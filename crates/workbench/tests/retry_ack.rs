//! Independent count-state oracle for the singleton retry fixture.

use std::collections::BTreeSet;

use model_workbench::{
    CheckReport, DiagnosticKind, Outcome, STUTTER_ACTION, State, Value, check, encode_trace,
    prepare, replay,
};

const SOURCE: &str = include_str!("../../../examples/retry-ack/retry_ack.model");
const FAIR_ACTIONS: [&str; 3] = ["retry", "receiveRequest", "receiveAck"];

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
enum Sender {
    #[default]
    Idle,
    Pending,
    Acked,
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Exchange {
    sender: Sender,
    requests: usize,
    acks: usize,
    applications: usize,
    duplicate: bool,
}

impl Exchange {
    fn decode(state: &State) -> Self {
        let get = |name| &state.iter().find(|field| field.name == name).unwrap().value;
        let atom = |name| match get(name) {
            Value::Atom(value) => value.name.as_str(),
            value => panic!("expected atom, got {value:?}"),
        };
        let queue_len = |name| match get(name) {
            Value::Seq(items) => {
                assert!(items.iter().all(
                    |item| matches!(item, Value::Atom(id) if id.sort == "RequestId" && id.name == "Job")
                ));
                items.len()
            }
            value => panic!("expected queue, got {value:?}"),
        };
        Self {
            sender: match atom("sender") {
                "Idle" => Sender::Idle,
                "Pending" => Sender::Pending,
                "Acked" => Sender::Acked,
                other => panic!("unexpected sender {other}"),
            },
            requests: queue_len("requests"),
            acks: queue_len("acks"),
            applications: match atom("effect") {
                "Never" => 0,
                "Once" => 1,
                "Repeated" => 2,
                other => panic!("unexpected effect {other}"),
            },
            duplicate: get("sawDuplicate") == &Value::Bool(true),
        }
    }

    fn successors(self, capacity: usize, deduplicate: bool) -> Vec<(&'static str, Self)> {
        let mut steps = Vec::new();
        match self.sender {
            Sender::Idle => steps.push((
                "start",
                Self {
                    sender: Sender::Pending,
                    requests: 1,
                    ..self
                },
            )),
            Sender::Acked => {}
            Sender::Pending => {
                if self.requests < capacity {
                    steps.push((
                        "retry",
                        Self {
                            requests: self.requests + 1,
                            ..self
                        },
                    ));
                }
                if self.requests > 0 {
                    steps.push((
                        "dropRequest",
                        Self {
                            requests: self.requests - 1,
                            ..self
                        },
                    ));
                    if self.acks < capacity {
                        let applications = if deduplicate {
                            1
                        } else {
                            (self.applications + 1).min(2)
                        };
                        steps.push((
                            "receiveRequest",
                            Self {
                                requests: self.requests - 1,
                                acks: self.acks + 1,
                                applications,
                                duplicate: self.applications > 0,
                                ..self
                            },
                        ));
                    }
                }
                if self.acks > 0 {
                    steps.push((
                        "dropAck",
                        Self {
                            acks: self.acks - 1,
                            ..self
                        },
                    ));
                    steps.push((
                        "receiveAck",
                        Self {
                            sender: Sender::Acked,
                            acks: self.acks - 1,
                            ..self
                        },
                    ));
                }
            }
        }
        steps
    }
}

fn graph_counts(capacity: usize) -> (u64, u64) {
    let initial = Exchange::default();
    let mut seen = BTreeSet::from([initial]);
    let mut todo = vec![initial];
    let mut edges = 0;
    while let Some(state) = todo.pop() {
        let successors = state.successors(capacity, true);
        edges += successors.len() as u64;
        for (_, destination) in successors {
            if seen.insert(destination) {
                todo.push(destination);
            }
        }
    }
    (seen.len() as u64, edges)
}

fn witness_states(report: &CheckReport, deduplicate: bool) -> Vec<Exchange> {
    let witness = report.witness.as_ref().unwrap();
    let mut states = vec![Exchange::decode(&witness.initial)];
    assert_eq!(states[0], Exchange::default());
    for step in &witness.steps {
        assert!(step.arguments.is_empty());
        let source = *states.last().unwrap();
        let destination = Exchange::decode(&step.destination);
        if step.action == STUTTER_ACTION {
            assert_eq!(source, destination);
        } else {
            assert!(
                source
                    .successors(1, deduplicate)
                    .contains(&(step.action.as_str(), destination)),
                "{source:?} cannot take {step:?}"
            );
        }
        states.push(destination);
    }
    states
}

#[test]
fn retry_has_successful_duplicate_and_double_apply_witnesses() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, property, expected, actions) in [
        ("Strong", "IsPending", Outcome::Found, &["start"][..]),
        (
            "Strong",
            "Completed",
            Outcome::Found,
            &["start", "receiveRequest", "receiveAck"],
        ),
        (
            "Strong",
            "DuplicateReceived",
            Outcome::Found,
            &[
                "start",
                "receiveRequest",
                "retry",
                "dropAck",
                "receiveRequest",
            ],
        ),
        (
            "Broken",
            "AtMostOnce",
            Outcome::Violation,
            &[
                "start",
                "receiveRequest",
                "retry",
                "dropAck",
                "receiveRequest",
            ],
        ),
    ] {
        let report = check(&document, scenario, property, None).unwrap();
        assert_eq!(report.outcome, expected);
        let last = *witness_states(&report, scenario != "Broken")
            .last()
            .unwrap();
        match property {
            "IsPending" => assert_eq!(last.sender, Sender::Pending),
            "Completed" => assert_eq!(last.sender, Sender::Acked),
            "DuplicateReceived" => assert!(last.duplicate && last.applications == 1),
            "AtMostOnce" => assert!(last.duplicate && last.applications == 2),
            _ => unreachable!(),
        }
        let witness = report.witness.as_ref().unwrap();
        assert_eq!(
            witness
                .steps
                .iter()
                .map(|step| step.action.as_str())
                .collect::<Vec<_>>(),
            actions
        );
        let bytes = encode_trace(&report).unwrap();
        let replayed = replay(&document, &bytes, None).unwrap();
        assert_eq!(&replayed.witness, witness);
        assert!(replayed.lasso.is_none());
    }
    for property in ["AtMostOnce", "AckedImpliesApplied"] {
        assert_eq!(
            check(&document, "Strong", property, None).unwrap().outcome,
            Outcome::Holds
        );
    }
}

#[test]
fn both_receive_relations_need_strong_fairness() {
    for strong in [
        [false, false, false],
        [false, false, true],
        [false, true, false],
    ] {
        let mut source = SOURCE.to_owned();
        for (action, strong) in FAIR_ACTIONS.into_iter().zip(strong) {
            if strong {
                source = source.replacen(
                    &format!("assume weak_fair({action}())"),
                    &format!("assume strong_fair({action}())"),
                    1,
                );
            }
        }
        let document = prepare(&source).unwrap();
        let report = check(&document, "Weak", "EventuallyAcked", None).unwrap();
        assert_eq!(report.outcome, Outcome::Violation);
        let states = witness_states(&report, true);
        let lasso = report.lasso.as_ref().unwrap();
        let trigger = lasso.trigger as usize;
        let start = lasso.loop_start as usize;
        assert_eq!(states[trigger].sender, Sender::Pending);
        assert!(
            states[trigger..]
                .iter()
                .all(|state| state.sender == Sender::Pending)
        );
        assert_eq!(states[start], *states.last().unwrap());
        let cycle = &states[start..];
        for (action, strong) in FAIR_ACTIONS.into_iter().zip(strong) {
            let enabled = |state: &Exchange| {
                state
                    .successors(1, true)
                    .iter()
                    .any(|(label, _)| *label == action)
            };
            let requires_occurrence = if strong {
                cycle.iter().any(enabled)
            } else {
                cycle.iter().all(enabled)
            };
            let occurs = cycle.windows(2).any(|edge| {
                edge[0] != edge[1] && edge[0].successors(1, true).contains(&(action, edge[1]))
            });
            assert!(!requires_occurrence || occurs, "unfair loop for {action}");
        }

        let bytes = encode_trace(&report).unwrap();
        let replayed = replay(&document, &bytes, None).unwrap();
        assert_eq!(replayed.lasso, report.lasso);
        assert_eq!(
            replay(&document, &bytes, Some(replayed.work - 1))
                .unwrap_err()
                .kind,
            DiagnosticKind::Cutoff
        );
    }
}

#[test]
fn strong_fairness_exhausts_the_expected_graph_at_each_capacity() {
    for (capacity, expected) in [(1, (15, 22)), (2, (28, 53)), (3, (45, 93))] {
        let source = SOURCE.replace("Seq<RequestId, 1>", &format!("Seq<RequestId, {capacity}>"));
        let document = prepare(&source).unwrap();
        let report = check(&document, "Strong", "EventuallyAcked", None).unwrap();
        assert_eq!(report.outcome, Outcome::Holds);
        assert_eq!(graph_counts(capacity), expected);
        assert_eq!((report.stats.states, report.stats.named_edges), expected);
        let limit = report.stats.work - 1;
        let limited = check(&document, "Strong", "EventuallyAcked", Some(limit)).unwrap();
        assert_eq!(limited.outcome, Outcome::Cutoff);
        assert_eq!(limited.stats.work, limit);
    }
}
