//! Independent direct-state oracle, crash controls, and action-by-action replay.
#[path = "durable_inbox/activation.rs"]
mod activation;
#[path = "fixtures/teaching_graph.rs"]
mod oracle;
#[path = "durable_inbox/refinement.rs"]
mod refinement;
#[cfg(feature = "model-session-study")]
#[path = "durable_inbox/session.rs"]
mod session;
use model_workbench::{
    Atom, Binding, Outcome, State, Step, Value, Witness, check, describe, encode_trace, prepare,
    replay,
};
use oracle::{Edge, edge};
use std::collections::{BTreeMap, VecDeque};
const MODEL: &str = include_str!("../../../examples/durable-inbox/durable_inbox.model");
const LEGACY_MODEL: &str = include_str!("fixtures/durable-inbox-v1.model");
const REQUESTS: &[&str] = &["First", "Second"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Inbox {
    requests: u8,
    inbox: u8,
    effects: u8,
    pending: u8,
    up: bool,
    crashed: bool,
    recovered: bool,
    acknowledged: u8,
    applications: [u8; 2],
    duplicate: bool,
}
const INITIAL: Inbox = Inbox {
    requests: 0,
    inbox: 0,
    effects: 0,
    pending: 0,
    up: true,
    crashed: false,
    recovered: false,
    acknowledged: 0,
    applications: [0; 2],
    duplicate: false,
};

fn successors(s: &Inbox, policy: usize) -> Vec<Edge<Inbox>> {
    let mut edges = Vec::new();
    for r in 0..2u8 {
        let bit = 1 << r;
        if s.requests & bit == 0 {
            edges.push(edge(
                "submit",
                &[r],
                Inbox {
                    requests: s.requests | bit,
                    ..*s
                },
            ));
        }
        if s.up && s.requests & bit != 0 && s.inbox & bit == 0 && (policy != 1 || s.pending == 0) {
            let mut next = *s;
            next.effects |= bit;
            next.applications[usize::from(r)] = if s.applications[usize::from(r)] == 0 {
                1
            } else {
                2
            };
            if policy == 1 {
                next.pending = bit;
            } else {
                next.inbox |= bit;
            }
            edges.push(edge(
                if policy == 1 { "apply" } else { "commit" },
                &[r],
                next,
            ));
        }
        if s.up && s.pending & bit != 0 {
            edges.push(edge(
                "recordMarker",
                &[r],
                Inbox {
                    inbox: s.inbox | bit,
                    pending: 0,
                    ..*s
                },
            ));
        }
        if s.up && s.requests & bit != 0 && s.inbox & bit != 0 {
            edges.push(edge(
                "duplicate",
                &[r],
                Inbox {
                    duplicate: s.duplicate || s.recovered,
                    ..*s
                },
            ));
        }
        if s.up && s.inbox & bit != 0 {
            edges.push(edge(
                "ack",
                &[r],
                Inbox {
                    acknowledged: s.acknowledged | bit,
                    ..*s
                },
            ));
        }
    }
    if s.up && !s.crashed {
        edges.push(edge(
            "crash",
            &[],
            Inbox {
                up: false,
                crashed: true,
                pending: 0,
                inbox: if policy == 2 { 0 } else { s.inbox },
                effects: if policy == 3 { 0 } else { s.effects },
                ..*s
            },
        ));
    }
    if !s.up {
        edges.push(edge(
            "recover",
            &[],
            Inbox {
                up: true,
                recovered: true,
                ..*s
            },
        ));
    }
    edges
}
#[derive(Clone, Copy)]
enum Encoding {
    Legacy,
    SumTypes,
}

fn decode(state: &State) -> Inbox {
    decode_state(state, Encoding::SumTypes)
}

fn decode_state(state: &State, encoding: Encoding) -> Inbox {
    let set = |name| oracle::mask(oracle::value(state, name), REQUESTS);
    let (up, crashed, recovered, pending) = match encoding {
        Encoding::Legacy => (
            oracle::boolean(state, "up"),
            oracle::boolean(state, "crashed"),
            oracle::boolean(state, "recovered"),
            set("pending"),
        ),
        Encoding::SumTypes => {
            let phase = oracle::ordinal(
                oracle::value(state, "phase"),
                &["Running", "Down", "Restarted"],
            );
            // The pending atom ordinals match the oracle's empty/First/Second masks.
            let pending = oracle::ordinal(
                oracle::value(state, "pending"),
                &["Idle", "AwaitingMarker(First)", "AwaitingMarker(Second)"],
            );
            (phase != 1, phase != 0, phase == 2, pending)
        }
    };
    Inbox {
        requests: set("requests"),
        inbox: set("inbox"),
        effects: set("effects"),
        pending,
        acknowledged: set("acknowledged"),
        up,
        crashed,
        recovered,
        duplicate: oracle::boolean(state, "duplicateAfterRecovery"),
        applications: oracle::map(
            oracle::value(state, "applications"),
            REQUESTS,
            &["Never", "Once", "Repeated"],
        )
        .try_into()
        .unwrap(),
    }
}

fn atom(sort: &str, name: &str) -> Value {
    Value::Atom(Atom {
        sort: sort.into(),
        name: name.into(),
    })
}

fn binding(name: &str, value: Value) -> Binding {
    Binding {
        name: name.into(),
        value,
    }
}

fn encode_state(state: &Inbox, encoding: Encoding, initial: &State) -> State {
    let set = |mask: u8| {
        Value::Set(
            REQUESTS
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1_u8 << *index) != 0)
                .map(|(_, request)| atom("Request", request))
                .collect(),
        )
    };
    let mut values = vec![
        binding("requests", set(state.requests)),
        binding("inbox", set(state.inbox)),
        binding("effects", set(state.effects)),
        binding("acknowledged", set(state.acknowledged)),
        binding("duplicateAfterRecovery", Value::Bool(state.duplicate)),
        binding(
            "applications",
            Value::Map(
                REQUESTS
                    .iter()
                    .zip(state.applications)
                    .map(|(request, count)| {
                        (
                            atom("Request", request),
                            atom("Count", ["Never", "Once", "Repeated"][usize::from(count)]),
                        )
                    })
                    .collect(),
            ),
        ),
    ];
    match encoding {
        Encoding::Legacy => values.extend([
            binding("pending", set(state.pending)),
            binding("up", Value::Bool(state.up)),
            binding("crashed", Value::Bool(state.crashed)),
            binding("recovered", Value::Bool(state.recovered)),
        ]),
        Encoding::SumTypes => {
            let phase = match (state.up, state.crashed, state.recovered) {
                (true, false, false) => "Running",
                (false, true, false) => "Down",
                (true, true, true) => "Restarted",
                other => panic!("nonrepresentable phase: {other:?}"),
            };
            let pending = match state.pending {
                0 => "Idle",
                1 => "AwaitingMarker(First)",
                2 => "AwaitingMarker(Second)",
                other => panic!("nonrepresentable pending set: {other}"),
            };
            values.extend([
                binding("phase", atom("Phase", phase)),
                binding("pending", atom("Write", pending)),
            ]);
        }
    }
    // Replay uses the order of declarations reported by the engine.
    assert_eq!(values.len(), initial.len());
    values.sort_by_key(|binding| {
        initial
            .iter()
            .position(|initial_binding| initial_binding.name == binding.name)
            .unwrap()
    });
    values
}

fn violated(s: &Inbox, property: &str) -> bool {
    match property {
        "AtMostOnce" => s.applications.contains(&2),
        "AckedEffect" => s.acknowledged & !s.effects != 0,
        _ => panic!("property"),
    }
}
#[test]
fn crash_boundaries_match_direct_oracle_and_shortest_broken_controls() {
    assert!(MODEL.len() <= model_workbench::SOURCE_BYTE_LIMIT);
    let doc = prepare(MODEL).unwrap();
    for (policy, scenario, expected) in [
        (0, "Safe", (60, 176)),
        (1, "Split", (154, 442)),
        (2, "Forgotten", (144, 440)),
        (3, "LostEffect", (100, 320)),
    ] {
        let (states, edges) = oracle::graph(INITIAL, |s| successors(s, policy));
        assert_eq!((states.len() as u64, edges), expected);
        let report = check(&doc, scenario, "Defined", None).unwrap();
        assert_eq!(report.outcome, Outcome::Holds);
        assert_eq!((report.stats.states, report.stats.named_edges), expected);
        let property = if policy == 3 {
            "AckedEffect"
        } else {
            "AtMostOnce"
        };
        let report = check(&doc, scenario, property, None).unwrap();
        let first = states
            .iter()
            .filter(|(s, _)| violated(s, property))
            .map(|(_, distance)| *distance)
            .min();
        if let Some(distance) = first {
            assert_eq!(report.outcome, Outcome::Violation);
            let witness = report.witness.as_ref().unwrap();
            assert_eq!(witness.steps.len(), distance);
            let end = oracle::validate(
                witness,
                INITIAL,
                decode,
                |v| oracle::ordinal(v, REQUESTS),
                |s| successors(s, policy),
            );
            assert!(violated(&end, property));
            assert_eq!(
                replay(&doc, &encode_trace(&report).unwrap(), None)
                    .unwrap()
                    .witness,
                *witness
            );
        } else {
            assert_eq!(report.outcome, Outcome::Holds);
        }
        eprintln!("inbox {scenario} graph={expected:?} shortest_failure={first:?}");
    }
    assert_eq!(
        check(&doc, "Safe", "AckedEffect", None).unwrap().outcome,
        Outcome::Holds
    );
}
#[test]
fn both_identities_complete_after_recovery_and_a_duplicate_is_observable() {
    let doc = prepare(MODEL).unwrap();
    let report = check(&doc, "Safe", "RecoveredBoth", None).unwrap();
    assert_eq!(report.outcome, Outcome::Found);
    let witness = report.witness.as_ref().unwrap();
    let end = oracle::validate(
        witness,
        INITIAL,
        decode,
        |v| oracle::ordinal(v, REQUESTS),
        |s| successors(s, 0),
    );
    assert!(end.recovered && end.duplicate && end.acknowledged == 3 && end.effects == 3);
    assert_eq!(end.applications, [1, 1]);
    assert_eq!(
        replay(&doc, &encode_trace(&report).unwrap(), None)
            .unwrap()
            .witness,
        *witness
    );
}

#[test]
fn commit_then_crash_before_ack_is_an_explicit_reachable_boundary() {
    let doc = prepare(MODEL).unwrap();
    let report = check(&doc, "Safe", "CrashBeforeAck", None).unwrap();
    assert_eq!(report.outcome, Outcome::Found);
    let witness = report.witness.as_ref().unwrap();
    let end = oracle::validate(
        witness,
        INITIAL,
        decode,
        |v| oracle::ordinal(v, REQUESTS),
        |s| successors(s, 0),
    );
    assert!(!end.up && end.inbox != 0 && end.acknowledged == 0);
    assert_eq!(end.inbox, end.effects);
    assert_eq!(witness.steps.len(), 3);
    assert_eq!(
        replay(&doc, &encode_trace(&report).unwrap(), None)
            .unwrap()
            .witness,
        *witness
    );
}

#[test]
fn retaining_a_pending_marker_on_crash_breaks_the_state_mapping() {
    let crash = "    phase := Down\n    pending := Idle\n";
    assert_eq!(MODEL.matches(crash).count(), 1);
    let mutant = MODEL.replacen(crash, "    phase := Down\n", 1);
    for (index, request) in REQUESTS.iter().enumerate() {
        let with_probe = |source: &str| {
            // Rule out a fresh application after recovery. Only a pending
            // write carried through the crash can satisfy this probe.
            let apply = "action apply(r: Request) when phase != Down";
            assert_eq!(source.matches(apply).count(), 1);
            let probe = source.replacen(apply, "action apply(r: Request) when phase == Running", 1);
            let body = probe.trim_end().strip_suffix('}').unwrap();
            format!(
                "{body}\n  predicate PendingAfterRecovery = phase == Restarted and pending == AwaitingMarker({request})\n\
                 find reachable PendingAfterRecovery in Split\n}}"
            )
        };
        let fixed_document = prepare(&with_probe(MODEL)).unwrap();
        let mutant_document = prepare(&with_probe(&mutant)).unwrap();
        let fixed = check(&fixed_document, "Split", "PendingAfterRecovery", None).unwrap();
        assert_eq!(fixed.outcome, Outcome::Unreachable);
        let mutant_report = check(&mutant_document, "Split", "PendingAfterRecovery", None).unwrap();
        assert_eq!(mutant_report.outcome, Outcome::Found);
        let witness = mutant_report.witness.as_ref().unwrap();
        let actions: Vec<_> = witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect();
        assert_eq!(actions, ["submit", "apply", "crash", "recover"]);
        let before_crash = decode(&witness.steps[1].destination);
        let observed = decode(&witness.steps[2].destination);
        let expected = successors(&before_crash, 1)
            .into_iter()
            .find(|edge| edge.action == "crash")
            .unwrap()
            .target;
        assert_eq!(expected.pending, 0);
        assert_eq!(
            observed,
            Inbox {
                pending: 1 << index,
                ..expected
            }
        );
        assert_ne!(observed, expected);
        let expected_recovery = successors(&expected, 1)
            .into_iter()
            .find(|edge| edge.action == "recover")
            .unwrap()
            .target;
        assert_eq!(expected_recovery.pending, 0);
        assert_eq!(
            decode(&witness.steps[3].destination),
            Inbox {
                pending: 1 << index,
                ..expected_recovery
            }
        );
    }
}

#[test]
fn each_encoding_admits_exactly_the_direct_oracles_labeled_graph() {
    for (source, encoding) in [
        (LEGACY_MODEL, Encoding::Legacy),
        (MODEL, Encoding::SumTypes),
    ] {
        let body = source.trim_end().strip_suffix('}').unwrap();
        for (policy, scenario) in ["Safe", "Split", "Forgotten", "LostEffect"]
            .into_iter()
            .enumerate()
        {
            let probe = format!(
                "{body}\n  predicate OraclePath = true\n  find reachable OraclePath in {scenario}\n}}"
            );
            let document = prepare(&probe).unwrap();
            let complete = check(&document, scenario, "Defined", None).unwrap();
            assert_eq!(complete.outcome, Outcome::Holds);
            assert_eq!(complete.stats.admissible_instances, 1);
            let mut report = check(&document, scenario, "OraclePath", None).unwrap();
            assert_eq!(report.outcome, Outcome::Found);
            let initial = report.witness.as_ref().unwrap().initial.clone();
            assert_eq!(decode_state(&initial, encoding), INITIAL);
            assert!(report.witness.as_ref().unwrap().steps.is_empty());

            let mut paths = BTreeMap::from([(INITIAL, Vec::<Step>::new())]);
            let mut frontier = VecDeque::from([INITIAL]);
            let mut named_edges = 0;
            while let Some(state) = frontier.pop_front() {
                for edge in successors(&state, policy) {
                    let destination = encode_state(&edge.target, encoding, &initial);
                    assert_eq!(decode_state(&destination, encoding), edge.target);
                    let mut steps = paths[&state].clone();
                    steps.push(Step {
                        action: edge.action.into(),
                        arguments: edge
                            .arguments
                            .iter()
                            .map(|&argument| {
                                binding("r", atom("Request", REQUESTS[usize::from(argument)]))
                            })
                            .collect(),
                        destination,
                    });
                    report.witness = Some(Witness {
                        initial: initial.clone(),
                        steps: steps.clone(),
                    });
                    let trace = encode_trace(&report).unwrap();
                    replay(&document, &trace, None).unwrap_or_else(|error| {
                        panic!("{scenario} {state:?} -> {edge:?}: {error}")
                    });
                    named_edges += 1;
                    if let std::collections::btree_map::Entry::Vacant(path) =
                        paths.entry(edge.target)
                    {
                        path.insert(steps);
                        frontier.push_back(edge.target);
                    }
                }
            }
            // Every distinct oracle edge is admitted. Equal complete totals then
            // exclude additional reachable states or labeled edges in the engine.
            assert_eq!(u64::try_from(paths.len()).unwrap(), complete.stats.states);
            assert_eq!(named_edges, complete.stats.named_edges);
        }
    }
}

#[test]
fn every_rewritten_query_matches_the_legacy_verdict_and_depth() {
    let legacy = prepare(LEGACY_MODEL).unwrap();
    let rewritten = prepare(MODEL).unwrap();
    let description = describe(&legacy).unwrap();
    assert_eq!(description, describe(&rewritten).unwrap());
    assert_eq!(description.queries.len(), 11);
    for query in description.queries {
        let old = check(&legacy, &query.scenario, &query.property, None).unwrap();
        let new = check(&rewritten, &query.scenario, &query.property, None).unwrap();
        assert_ne!(new.outcome, Outcome::Cutoff);
        assert_eq!(old.outcome, new.outcome, "{query:?}");
        assert_eq!(old.selection.bindings, new.selection.bindings);
        assert_eq!(
            old.witness.as_ref().map(|witness| witness.steps.len()),
            new.witness.as_ref().map(|witness| witness.steps.len())
        );
        eprintln!(
            "inbox {}/{} legacy_work={} rewritten_work={}",
            query.scenario, query.property, old.stats.work, new.stats.work
        );
        for (document, report) in [(&legacy, &old), (&rewritten, &new)] {
            if let Some(witness) = &report.witness {
                assert_eq!(
                    &replay(document, &encode_trace(report).unwrap(), None)
                        .unwrap()
                        .witness,
                    witness
                );
            }
        }
    }
}
