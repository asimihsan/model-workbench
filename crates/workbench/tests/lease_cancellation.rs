//! Differential check of participant symmetry on a lease and cancellation history.

#![cfg(feature = "safety-orbit-study")]

#[path = "fixtures/teaching_graph.rs"]
mod oracle;

use std::collections::{BTreeMap, btree_map::Entry};

use model_workbench::{
    Coverage, DiagnosticKind, Outcome, check, check_safety_orbits, encode_trace, prepare, replay,
};
use oracle::{Edge, edge};
use proptest::prelude::*;

const MODEL: &str = include_str!("../../../examples/lease-cancellation/lease_cancellation.model");
const PHASES: &[&str] = &["Idle", "Waiting", "Owning"];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Lease {
    phases: Vec<u8>,
    canceled: u8,
    available: bool,
}

impl Lease {
    fn initial(size: usize) -> Self {
        Self {
            phases: vec![0; size],
            canceled: 0,
            available: true,
        }
    }

    fn with_phase(&self, index: usize, phase: u8) -> Self {
        let mut state = self.clone();
        state.phases[index] = phase;
        state
    }

    fn exclusive(&self) -> bool {
        self.phases.iter().filter(|&&phase| phase == 2).count() <= 1
    }

    fn orbit(&self) -> (bool, Vec<(u8, bool)>) {
        let mut rows: Vec<_> = self
            .phases
            .iter()
            .enumerate()
            .map(|(index, &phase)| (phase, self.canceled & (1 << index) != 0))
            .collect();
        rows.sort_unstable();
        (self.available, rows)
    }
}

fn successors(state: &Lease, broken: bool) -> Vec<Edge<Lease>> {
    let mut edges = Vec::new();
    for (index, phase) in state.phases.iter().enumerate() {
        let arg = [u8::try_from(index).unwrap()];
        match *phase {
            0 => edges.push(edge("request", &arg, state.with_phase(index, 1))),
            1 => {
                if state.available {
                    let mut next = state.with_phase(index, 2);
                    next.available = false;
                    edges.push(edge("claim", &arg, next));
                }
                let mut next = state.with_phase(index, 0);
                next.canceled |= 1 << index;
                next.available |= broken;
                edges.push(edge("cancel", &arg, next));
            }
            2 => {
                let mut next = state.with_phase(index, 0);
                next.available = !next.phases.contains(&2);
                edges.push(edge("release", &arg, next));
            }
            _ => unreachable!(),
        }
    }
    edges
}

fn decode(state: &model_workbench::State, names: &[&str]) -> Lease {
    Lease {
        phases: oracle::map(oracle::value(state, "phase"), names, PHASES),
        canceled: oracle::mask(oracle::value(state, "canceled"), names),
        available: oracle::boolean(state, "available"),
    }
}

fn verify(size: usize, broken: bool) {
    let document = prepare(&MODEL.replace("exactly 3", &format!("exactly {size}"))).unwrap();
    let scenario = if broken { "Broken" } else { "Safe" };
    let (states, labeled_edges) =
        oracle::graph(Lease::initial(size), |state| successors(state, broken));

    // Compare full successor multisets for all representatives of each orbit.
    // Distinct grounded actions can reach the same successor orbit.
    let mut orbits = BTreeMap::new();
    for state in states.keys() {
        let mut signature: Vec<_> = successors(state, broken)
            .into_iter()
            .map(|edge| (edge.action, edge.target.orbit()))
            .collect();
        signature.sort_unstable();
        match orbits.entry(state.orbit()) {
            Entry::Vacant(entry) => {
                entry.insert(signature);
            }
            Entry::Occupied(entry) => assert_eq!(entry.get(), &signature),
        }
    }

    let labeled = check(&document, scenario, "Defined", None).unwrap();
    let reduced = check_safety_orbits(&document, scenario, "Defined", "Worker", None).unwrap();
    assert_eq!(labeled.outcome, Outcome::Holds);
    assert_eq!(reduced.outcome, Outcome::Holds);
    assert_eq!(labeled.coverage, Coverage::Labeled);
    assert_eq!(reduced.coverage, Coverage::Representatives);
    assert_eq!(labeled.stats.states, states.len() as u64);
    assert_eq!(labeled.stats.named_edges, labeled_edges);
    assert_eq!(reduced.stats.states, orbits.len() as u64);
    assert_eq!(
        reduced.stats.named_edges,
        orbits.values().map(|edges| edges.len() as u64).sum::<u64>()
    );

    let labeled = check(&document, scenario, "Exclusive", None).unwrap();
    let reduced = check_safety_orbits(&document, scenario, "Exclusive", "Worker", None).unwrap();
    assert_eq!(labeled.outcome, reduced.outcome);
    let shortest = states
        .iter()
        .filter(|(state, _)| !state.exclusive())
        .map(|(_, depth)| *depth)
        .min();
    assert_eq!(
        labeled.witness.as_ref().map(|witness| witness.steps.len()),
        shortest
    );
    assert_eq!(
        reduced.witness.as_ref().map(|witness| witness.steps.len()),
        shortest
    );
    if let Some(witness) = &reduced.witness {
        assert_eq!(reduced.outcome, Outcome::Violation);
        let names: Vec<_> = reduced.selection.scope["Worker"]
            .iter()
            .map(String::as_str)
            .collect();
        let terminal = oracle::validate(
            witness,
            Lease::initial(size),
            |state| decode(state, &names),
            |argument| oracle::ordinal(argument, &names),
            |state| successors(state, broken),
        );
        assert!(!terminal.exclusive());
        let trace = encode_trace(&reduced).unwrap();
        assert_eq!(replay(&document, &trace, None).unwrap().witness, *witness);
    } else {
        assert_eq!(reduced.outcome, Outcome::Holds);
    }
}

#[test]
fn fixed_lease_cases_match_labeled_and_reduced_graphs() {
    verify(3, false);
    verify(3, true);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn lease_graphs_preserve_successor_orbits(size in 2_usize..=4, broken in any::<bool>()) {
        verify(size, broken);
    }
}

#[test]
fn a_named_cancellation_obligation_requires_labeled_execution() {
    let document = prepare(MODEL).unwrap();
    let labeled = check(&document, "Named", "LeadNeverCanceled", None).unwrap();
    assert_eq!(labeled.outcome, Outcome::Violation);
    let witness = labeled.witness.as_ref().unwrap();
    assert_eq!(witness.steps.len(), 2);
    assert_eq!(
        replay(&document, &encode_trace(&labeled).unwrap(), None)
            .unwrap()
            .witness,
        *witness
    );
    let reduced = check_safety_orbits(&document, "Named", "LeadNeverCanceled", "Worker", None);
    assert_eq!(reduced.unwrap_err().kind, DiagnosticKind::Unsupported);
}

#[test]
#[ignore = "dedicated native lease orbit paired profile"]
fn native_lease_orbit_profile() {
    let mode = std::env::var("WORKBENCH_W18_MODE").unwrap();
    let source = MODEL.replace("exactly 3", "exactly 4");
    let repeats = 16;
    let mut last = None;
    for _ in 0..repeats {
        let document = prepare(&source).unwrap();
        let report = match mode.as_str() {
            "labeled" => check(&document, "Safe", "Exclusive", None).unwrap(),
            "reduced" => {
                check_safety_orbits(&document, "Safe", "Exclusive", "Worker", None).unwrap()
            }
            _ => panic!("unexpected lease profile arm"),
        };
        assert_eq!(report.outcome, Outcome::Holds);
        if let Some(previous) = last {
            assert_eq!(previous, report.stats);
        }
        last = Some(report.stats);
    }
    let stats = last.unwrap();
    println!(
        "W18_LEASE {}",
        serde_json::json!({
            "mode": mode, "participants": 4, "repeats": repeats,
            "outcome": "holds", "states": stats.states, "named_edges": stats.named_edges,
            "work": stats.work, "structural_work": stats.structural_work,
            "transition_work": stats.transition_work,
        })
    );
}
