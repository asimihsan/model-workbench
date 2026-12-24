//! Direct-state oracle infrastructure; transition functions live in each test.
use model_workbench::{State, Value, Witness};
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Debug,
};

#[derive(Clone, Debug)]
pub struct Edge<S> {
    pub action: &'static str,
    pub arguments: Vec<u8>,
    pub target: S,
}
pub fn edge<S>(action: &'static str, arguments: &[u8], target: S) -> Edge<S> {
    Edge {
        action,
        arguments: arguments.to_vec(),
        target,
    }
}
pub fn graph<S: Clone + Ord>(
    initial: S,
    successors: impl Fn(&S) -> Vec<Edge<S>>,
) -> (BTreeMap<S, usize>, u64) {
    let mut seen = BTreeMap::from([(initial.clone(), 0)]);
    let mut queue = VecDeque::from([initial]);
    let mut count = 0;
    while let Some(state) = queue.pop_front() {
        let distance = seen[&state] + 1;
        let edges = successors(&state);
        count += u64::try_from(edges.len()).unwrap();
        for edge in edges {
            if let std::collections::btree_map::Entry::Vacant(entry) =
                seen.entry(edge.target.clone())
            {
                entry.insert(distance);
                queue.push_back(edge.target);
            }
        }
    }
    (seen, count)
}
pub fn validate<S: Debug + Clone + Eq>(
    witness: &Witness,
    initial: S,
    decode: impl Fn(&State) -> S,
    argument: impl Fn(&Value) -> u8,
    successors: impl Fn(&S) -> Vec<Edge<S>>,
) -> S {
    let mut previous = decode(&witness.initial);
    assert_eq!(previous, initial);
    for step in &witness.steps {
        let target = decode(&step.destination);
        let arguments: Vec<_> = step.arguments.iter().map(|b| argument(&b.value)).collect();
        assert!(
            successors(&previous)
                .iter()
                .any(|edge| edge.action == step.action
                    && edge.arguments == arguments
                    && edge.target == target),
            "illegal direct-oracle edge: {previous:?} -> {step:?}"
        );
        previous = target;
    }
    previous
}
pub fn value<'a>(state: &'a State, name: &str) -> &'a Value {
    &state
        .iter()
        .find(|b| b.name == name)
        .unwrap_or_else(|| panic!("missing {name}"))
        .value
}
pub fn boolean(state: &State, name: &str) -> bool {
    let Value::Bool(value) = value(state, name) else {
        panic!("expected bool {name}")
    };
    *value
}
pub fn ordinal(value: &Value, names: &[&str]) -> u8 {
    let Value::Atom(atom) = value else {
        panic!("expected atom {value:?}")
    };
    u8::try_from(
        names
            .iter()
            .position(|name| *name == atom.name)
            .unwrap_or_else(|| panic!("unknown {atom:?}")),
    )
    .unwrap()
}
pub fn mask(value: &Value, names: &[&str]) -> u8 {
    let Value::Set(values) = value else {
        panic!("expected set")
    };
    values
        .iter()
        .fold(0, |bits, value| bits | (1 << ordinal(value, names)))
}
pub fn map(value: &Value, keys: &[&str], values: &[&str]) -> Vec<u8> {
    let Value::Map(entries) = value else {
        panic!("expected map")
    };
    let mut result = vec![u8::MAX; keys.len()];
    for (key, value) in entries {
        result[usize::from(ordinal(key, keys))] = ordinal(value, values);
    }
    assert!(!result.contains(&u8::MAX));
    result
}
