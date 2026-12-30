//! Cross-check every reachable state and grounded edge, including inputs after
//! the first counterexample. The independent receive-view oracle owns expectations.
use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

use super::SessionModel;
use crate::{Atom, Binding, Instance, State, Value, prepare};

const SOURCE: &str = include_str!("../../../../examples/ben-or/one_round.model");
const LIMIT: u64 = 100_000_000;

fn replicas(names: &str) -> Value {
    Value::Set(
        names
            .chars()
            .map(|name| {
                Value::Atom(Atom {
                    sort: "Replica".into(),
                    name: name.to_string(),
                })
            })
            .collect(),
    )
}

fn encode(state: &State) -> String {
    assert_eq!(state.len(), 2);
    let mut key = String::new();
    for (field, sort, labels) in [
        (
            "sent",
            "Response",
            &[
                "Silent",
                "Proposed",
                "Uncertain",
                "EndorsedZero",
                "EndorsedOne",
            ][..],
        ),
        ("decision", "Choice", &["Pending", "Zero", "One"][..]),
    ] {
        let value = &state
            .iter()
            .find(|binding| binding.name == field)
            .unwrap()
            .value;
        let Value::Map(entries) = value else {
            panic!("missing {field}")
        };
        assert_eq!(entries.len(), 6);
        for name in ["A", "B", "C", "D", "E", "F"] {
            let (_, value) = entries
                .iter()
                .find(|(key, _)| matches!(key, Value::Atom(atom) if atom.sort == "Replica" && atom.name == name))
                .unwrap();
            let Value::Atom(a) = value else {
                panic!("bad {field}")
            };
            assert_eq!(a.sort, sort);
            key.push(char::from(
                b'0' + labels.iter().position(|&label| label == a.name).unwrap() as u8,
            ));
        }
    }
    key
}

fn graph(model: &SessionModel, instance: &Instance) -> String {
    let pin = model.bind(Some(instance), LIMIT).unwrap();
    let mut session = pin.open(LIMIT).unwrap();
    session.select_unique_initial().unwrap();
    let mut pending = vec![session.current.take().unwrap()];
    let mut seen = BTreeSet::new();
    let initial = encode(&session.named(pending[0].clone()));
    let mut rows = vec![format!("I {initial}\n")];
    while let Some(state) = pending.pop() {
        let source = encode(&session.named(state.clone()));
        if !seen.insert(source.clone()) {
            continue;
        }
        assert!(seen.len() <= 100_000);
        session.current = Some(state);
        let flags = [
            "Agreement",
            "UnanimousValidity",
            "SomeoneDecides",
            "EveryoneDecides",
        ]
        .map(|name| u8::from(session.evaluate_named(name).unwrap()));
        rows.push(format!(
            "S {source} {}{}{}{}\n",
            flags[0], flags[1], flags[2], flags[3]
        ));
        let edges = session
            .execution
            .enabled_edges(session.current().unwrap(), &session.meter)
            .unwrap();
        for edge in edges {
            pending.push(edge.target.clone());
            let step = crate::report::named_step(&model.selected, edge);
            let [
                Binding {
                    name,
                    value: Value::Atom(atom),
                },
            ] = step.arguments.as_slice()
            else {
                panic!("bad grounding")
            };
            assert_eq!(name, "p");
            assert_eq!(atom.sort, "Replica");
            rows.push(format!(
                "E {source} {} {} {}\n",
                step.action,
                atom.name,
                encode(&step.destination)
            ));
        }
    }
    rows.sort_unstable();
    let digest = crate::lower_hex(&Sha256::digest(rows.concat().as_bytes()));
    let decoded = crate::report::instance(&model.selected, pin.constants.clone());
    let binding = |name| {
        &decoded
            .bindings
            .iter()
            .find(|binding| binding.name == name)
            .unwrap()
            .value
    };
    let names = |name| {
        let Value::Set(values) = binding(name) else {
            panic!("expected replica set for {name}")
        };
        let mut names: Vec<_> = values
            .iter()
            .map(|value| {
                let Value::Atom(atom) = value else {
                    panic!("expected a replica")
                };
                assert_eq!(atom.sort, "Replica");
                atom.name.as_str()
            })
            .collect();
        names.sort_unstable();
        if names.is_empty() {
            "-".to_owned()
        } else {
            names.join("")
        }
    };
    let flag = |name| {
        let Value::Bool(value) = binding(name) else {
            panic!("expected Boolean for {name}")
        };
        u8::from(*value)
    };
    format!(
        "{} {} {}{}{} {} {} {digest}",
        names("faulty"),
        names("ones"),
        flag("strictEndorse"),
        flag("strictDecide"),
        flag("decisionsEnabled"),
        seen.len(),
        rows.len() - seen.len() - 1,
    )
}

#[test]
#[ignore = "paired with examples/ben-or/check_graph.py by mise run check:ben-or-graph"]
fn one_round_graph_inventory() {
    let document = prepare(SOURCE).unwrap();
    println!();
    for (scenario, faulty, endorse, decide) in [
        ("AllInputs", "F", true, true),
        ("AllEarlyEndorse", "F", false, true),
        ("AllEarlyDecide", "F", true, false),
        ("AllEarlyBoth", "F", false, false),
        ("AllTwoFaults", "EF", true, true),
    ] {
        let model = SessionModel::prepare_with_predicates(
            &document,
            scenario,
            "Agreement",
            &["UnanimousValidity", "SomeoneDecides", "EveryoneDecides"],
        )
        .unwrap();
        for mask in 0..(1 << (6 - faulty.len())) {
            let ones: String = ('A'..='F')
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, n)| n)
                .collect();
            let instance = Instance {
                scope: model.selected.atoms.clone(),
                bindings: vec![
                    Binding::new("faulty", replicas(faulty)),
                    Binding::new("ones", replicas(&ones)),
                    Binding::new("strictEndorse", Value::Bool(endorse)),
                    Binding::new("strictDecide", Value::Bool(decide)),
                    Binding::new("decisionsEnabled", Value::Bool(true)),
                ],
            };
            println!("BEN2 {scenario} {mask} {}", graph(&model, &instance));
        }
    }
}
