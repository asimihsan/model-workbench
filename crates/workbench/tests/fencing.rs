use std::collections::{BTreeMap, BTreeSet, VecDeque};

use model_workbench::{
    Binding, Outcome, State as NamedState, Value, Witness, check, check_instance, decode_instance,
    encode_instance, encode_trace, prepare, replay,
};

#[path = "fencing/fence_ack.rs"]
mod fence_ack;

const MODEL: &str = include_str!("../../../examples/fencing/fencing.model");

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct State {
    lease: u8,
    paused: bool,
    pending: u8,
    stored: u8,
    staged: bool,
    acknowledged: u8,
    applied: u8,
    stale: bool,
    restarted: bool,
}

const INITIAL: State = State {
    lease: 0,
    paused: false,
    pending: 0,
    stored: 0,
    staged: false,
    acknowledged: 0,
    applied: 0,
    stale: false,
    restarted: false,
};

type Edge = (State, &'static str, Option<u8>, State);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Policy {
    Safe,
    LeaseOnly,
    VolatileFence,
    EarlyAck,
    DurableAck,
}

impl Policy {
    fn split(self) -> bool {
        matches!(self, Self::EarlyAck | Self::DurableAck)
    }
}

// A direct resource FSM, independent of the DSL evaluator and its values.
// Client 0 holds epoch 1; client 1 can obtain epoch 2 after expiry.
fn successors(source: State, policy: Policy) -> Vec<Edge> {
    let mut edges = Vec::new();
    let mut add = |name, client, destination| edges.push((source, name, client, destination));
    if source.lease == 0 {
        add("expire", None, State { lease: 1, ..source });
    }
    if source.lease == 1 {
        add("grant", None, State { lease: 2, ..source });
    }
    if source.paused {
        add(
            "resume",
            None,
            State {
                paused: false,
                ..source
            },
        );
    } else {
        add(
            "pause",
            None,
            State {
                paused: true,
                ..source
            },
        );
    }
    for client in 0..2 {
        let mask = 1 << client;
        let sender_runs = if client == 0 {
            !source.paused
        } else {
            source.lease == 2
        };
        if source.pending & mask == 0 && sender_runs {
            add(
                "publish",
                Some(client),
                State {
                    pending: source.pending | mask,
                    ..source
                },
            );
        }
        if source.pending & mask != 0 {
            let token = client + 1;
            let active_fence = if source.staged { 2 } else { source.stored };
            let accepted = policy == Policy::LeaseOnly || token >= active_fence;
            add(
                "deliver",
                Some(client),
                State {
                    pending: source.pending & !mask,
                    stored: if accepted { token } else { source.stored },
                    applied: if accepted { token } else { source.applied },
                    stale: source.stale || (accepted && token < source.acknowledged),
                    ..source
                },
            );
        }
    }
    if source.lease == 2 {
        if policy.split() {
            if !source.staged && source.stored < 2 {
                add(
                    "stageFence",
                    None,
                    State {
                        staged: true,
                        ..source
                    },
                );
            }
            if source.acknowledged < 2
                && (source.stored == 2 || (policy == Policy::EarlyAck && source.staged))
            {
                add(
                    "acknowledgeFence",
                    None,
                    State {
                        acknowledged: 2,
                        ..source
                    },
                );
            }
        } else {
            add(
                "fence",
                None,
                State {
                    stored: 2,
                    acknowledged: 2,
                    ..source
                },
            );
        }
    }
    if source.staged {
        add(
            "persistFence",
            None,
            State {
                staged: false,
                stored: 2,
                ..source
            },
        );
    }
    if !source.restarted {
        add(
            "restart",
            None,
            State {
                stored: if policy == Policy::VolatileFence {
                    0
                } else {
                    source.stored
                },
                staged: false,
                restarted: true,
                ..source
            },
        );
    }
    edges
}

fn graph(policy: Policy) -> (BTreeMap<State, usize>, BTreeSet<Edge>) {
    let mut states = BTreeMap::from([(INITIAL, 0)]);
    let mut queue = VecDeque::from([INITIAL]);
    let mut edges = BTreeSet::new();
    while let Some(source) = queue.pop_front() {
        let distance = states[&source] + 1;
        for edge in successors(source, policy) {
            if let std::collections::btree_map::Entry::Vacant(entry) = states.entry(edge.3) {
                entry.insert(distance);
                queue.push_back(edge.3);
            }
            edges.insert(edge);
        }
    }
    (states, edges)
}

fn decode(values: &NamedState) -> State {
    let value = |name| {
        &values
            .iter()
            .find(|value| value.name == name)
            .unwrap()
            .value
    };
    let boolean = |name| match value(name) {
        Value::Bool(value) => *value,
        other => panic!("{name}: {other:?}"),
    };
    let ordinal = |name, names: &[&str]| match value(name) {
        Value::Atom(atom) => {
            u8::try_from(names.iter().position(|name| *name == atom.name).unwrap()).unwrap()
        }
        other => panic!("{name}: {other:?}"),
    };
    let pending = match value("pending") {
        Value::Set(clients) => clients.iter().fold(0, |mask, client| match client {
            Value::Atom(atom) if atom.name == "Alice" => mask | 1,
            Value::Atom(atom) if atom.name == "Bob" => mask | 2,
            other => panic!("unexpected client {other:?}"),
        }),
        other => panic!("pending: {other:?}"),
    };
    State {
        lease: ordinal("lease", &["Old", "Expired", "New"]),
        paused: boolean("paused"),
        pending,
        stored: ordinal("stored", &["Zero", "One", "Two"]),
        staged: values.iter().any(|binding| binding.name == "staged") && boolean("staged"),
        acknowledged: ordinal("acknowledged", &["Zero", "One", "Two"]),
        applied: ordinal("applied", &["Zero", "One", "Two"]),
        stale: boolean("stale"),
        restarted: boolean("restarted"),
    }
}

fn validate(witness: &Witness, policy: Policy) -> State {
    let mut previous = decode(&witness.initial);
    assert_eq!(previous, INITIAL);
    for step in &witness.steps {
        let client = match step.arguments.as_slice() {
            [] => None,
            [
                Binding {
                    name,
                    value: Value::Atom(atom),
                },
            ] if name == "c" => Some(match atom.name.as_str() {
                "Alice" => 0,
                "Bob" => 1,
                _ => panic!("client"),
            }),
            other => panic!("unexpected arguments {other:?}"),
        };
        let destination = decode(&step.destination);
        assert!(
            successors(previous, policy)
                .iter()
                .any(|edge| { edge.1 == step.action && edge.2 == client && edge.3 == destination }),
            "illegal oracle edge {previous:?} -> {step:?}"
        );
        previous = destination;
    }
    previous
}

#[test]
fn fencing_verdicts_counts_and_shortest_failures_match_resource_oracle() {
    assert!(MODEL.len() <= model_workbench::SOURCE_BYTE_LIMIT);
    let doc = prepare(MODEL).unwrap();
    for (policy, scenario) in [
        (Policy::Safe, "Safe"),
        (Policy::LeaseOnly, "LeaseOnly"),
        (Policy::VolatileFence, "VolatileFence"),
    ] {
        let (states, edges) = graph(policy);
        let exhausted = check(&doc, scenario, "Defined", None).unwrap();
        assert_eq!(exhausted.outcome, Outcome::Holds);
        assert_eq!(exhausted.stats.states, u64::try_from(states.len()).unwrap());
        assert_eq!(
            exhausted.stats.named_edges,
            u64::try_from(edges.len()).unwrap()
        );
        let report = check(&doc, scenario, "NoStaleWrites", None).unwrap();
        let first_failure = states
            .iter()
            .filter(|(state, _)| state.stale)
            .map(|(_, distance)| *distance)
            .min();
        if let Some(distance) = first_failure {
            assert_eq!(report.outcome, Outcome::Violation);
            let witness = report.witness.as_ref().unwrap();
            assert_eq!(witness.steps.len(), distance);
            assert!(validate(witness, policy).stale);
            assert_eq!(
                replay(&doc, &encode_trace(&report).unwrap(), None)
                    .unwrap()
                    .witness,
                *witness
            );
        } else {
            assert_eq!(report.outcome, Outcome::Holds);
            assert_eq!(policy, Policy::Safe);
        }
        eprintln!(
            "fencing policy={scenario} states={} named_edges={} first_failure={first_failure:?}",
            states.len(),
            edges.len()
        );
    }
}

#[test]
fn newer_handoff_is_useful_but_a_lease_grant_alone_does_not_fence() {
    let doc = prepare(MODEL).unwrap();
    let (states, _) = graph(Policy::Safe);
    for property in ["NewOwnerWrote", "GrantAloneIsNotFence"] {
        let report = check(&doc, "Safe", property, None).unwrap();
        assert_eq!(report.outcome, Outcome::Found);
        let witness = report.witness.as_ref().unwrap();
        let end = validate(witness, Policy::Safe);
        let matches = |state: &State| match property {
            "NewOwnerWrote" => state.acknowledged == 2 && state.applied == 2,
            _ => state.lease == 2 && state.acknowledged == 0 && state.applied == 1,
        };
        assert!(matches(&end));
        assert_eq!(
            witness.steps.len(),
            states
                .iter()
                .filter(|(state, _)| matches(state))
                .map(|(_, distance)| *distance)
                .min()
                .unwrap()
        );
        let pin = decode_instance(&doc, &encode_instance(&report).unwrap()).unwrap();
        assert_eq!(
            check_instance(&doc, "Safe", "NoStaleWrites", &pin, None)
                .unwrap()
                .outcome,
            Outcome::Holds
        );
        assert_eq!(
            replay(&doc, &encode_trace(&report).unwrap(), None)
                .unwrap()
                .witness,
            *witness
        );
    }
}
