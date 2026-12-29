use std::collections::{HashSet, VecDeque};

use model_workbench::satisfiability::{
    InductionObligation, InductionOutcome, check_induction, verify_induction,
};
use model_workbench::{
    DiagnosticKind, Outcome, State, Value, check, encode_trace, prepare, replay,
};

use super::LIMIT;

const QUORUM: &str = include_str!("../../../../examples/ben-or/quorum_induction.model");
const SENDERS: [&str; 5] = ["endorseA", "endorseB", "endorseC", "endorseD", "endorseE"];

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
struct Votes {
    zero: u8,
    one: u8,
    decided: u8,
}

impl Votes {
    fn edges(self, honest_threshold: u32) -> Vec<(&'static str, Option<bool>, Self)> {
        let mut edges = Vec::new();
        for (slot, action) in SENDERS.into_iter().enumerate() {
            let mask = 1 << slot;
            if (self.zero | self.one) & mask == 0 {
                edges.push((
                    action,
                    Some(false),
                    Self {
                        zero: self.zero | mask,
                        ..self
                    },
                ));
                edges.push((
                    action,
                    Some(true),
                    Self {
                        one: self.one | mask,
                        ..self
                    },
                ));
            }
        }
        for (action, votes, bit) in [("decideZero", self.zero, 1), ("decideOne", self.one, 2)] {
            if votes.count_ones() >= honest_threshold && self.decided & bit == 0 {
                edges.push((
                    action,
                    None,
                    Self {
                        decided: self.decided | bit,
                        ..self
                    },
                ));
            }
        }
        edges
    }

    fn assert_state(self, actual: &State) {
        let mut expected = vec![
            ("decidedZero".to_owned(), self.decided & 1 != 0),
            ("decidedOne".to_owned(), self.decided & 2 != 0),
        ];
        for (slot, sender) in "ABCDE".chars().enumerate() {
            let mask = 1 << slot;
            expected.push((format!("zero{sender}"), self.zero & mask != 0));
            expected.push((format!("one{sender}"), self.one & mask != 0));
        }
        assert_eq!(actual.len(), expected.len());
        for (name, value) in expected {
            assert!(
                actual
                    .iter()
                    .any(|field| field.name == name && field.value == Value::Bool(value)),
                "expected {name}={value} in {actual:?}"
            );
        }
    }
}

fn explore(threshold: u32) -> (usize, usize, Option<usize>) {
    let mut seen = HashSet::from([Votes::default()]);
    let mut pending = VecDeque::from([(Votes::default(), 0)]);
    let mut edges = 0;
    while let Some((state, depth)) = pending.pop_front() {
        if state.decided == 3 {
            return (seen.len(), edges, Some(depth));
        }
        for (_, _, next) in state.edges(threshold) {
            edges += 1;
            if seen.insert(next) {
                pending.push_back((next, depth + 1));
            }
        }
    }
    (seen.len(), edges, None)
}

#[test]
fn agreement_requires_the_quorum_evidence_for_induction() {
    let document = prepare(QUORUM).unwrap();
    let ordinary = check(&document, "FourVotes", "Agreement", Some(LIMIT)).unwrap();
    let (states, edges, failure) = explore(3);
    assert_eq!(failure, None);
    assert_eq!(ordinary.outcome, Outcome::Holds);
    assert_eq!(
        (ordinary.stats.states, ordinary.stats.named_edges),
        (states as u64, edges as u64)
    );
    let backed = check(&document, "FourVotes", "BackedAgreement", Some(LIMIT)).unwrap();
    assert_eq!(backed.outcome, Outcome::Holds);
    assert_eq!(
        (backed.stats.states, backed.stats.named_edges),
        (states as u64, edges as u64)
    );
    for predicate in ["ZeroDecision", "OneDecision"] {
        let result = check(&document, "FourVotes", predicate, Some(LIMIT)).unwrap();
        assert_eq!(result.outcome, Outcome::Found);
        assert_eq!(result.witness.unwrap().steps.len(), 4);
    }
    assert!(matches!(
        check_induction(&document, "FourVotes", "Agreement", LIMIT)
            .unwrap()
            .outcome,
        InductionOutcome::NonInductive { .. },
    ));
    let proof = check_induction(&document, "FourVotes", "BackedAgreement", LIMIT).unwrap();
    let InductionOutcome::Holds(evidence) = proof.outcome else {
        panic!("{proof:?}")
    };
    assert_eq!(evidence.seed.as_deref(), Some([false; 12].as_slice()));
    assert!(
        evidence
            .proofs
            .iter()
            .map(|proof| proof.obligation)
            .eq(std::iter::once(InductionObligation::Initial)
                .chain((0..7).map(InductionObligation::Preserve)))
    );
    let work =
        verify_induction(&document, "FourVotes", "BackedAgreement", &evidence, LIMIT).unwrap();
    assert_eq!(
        verify_induction(
            &document,
            "FourVotes",
            "BackedAgreement",
            &evidence,
            work - 1
        )
        .unwrap_err()
        .kind,
        DiagnosticKind::Cutoff,
    );
    assert_eq!(
        verify_induction(&document, "ThreeVotes", "BackedAgreement", &evidence, LIMIT)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay,
    );
    let no_one_backing = QUORUM.replace(
        "    and (decidedOne implies quorum(oneA, oneB, oneC, oneD, oneE))\n",
        "",
    );
    assert_ne!(no_one_backing, QUORUM);
    let mutant = prepare(&no_one_backing).unwrap();
    assert!(matches!(
        check_induction(&mutant, "FourVotes", "BackedAgreement", LIMIT)
            .unwrap()
            .outcome,
        InductionOutcome::NonInductive { .. },
    ));
}

#[test]
fn lowered_quorum_admits_a_replayable_shortest_disagreement() {
    let document = prepare(QUORUM).unwrap();
    let ordinary = check(&document, "ThreeVotes", "Agreement", Some(LIMIT)).unwrap();
    assert_eq!(ordinary.outcome, Outcome::Violation);
    assert_eq!(
        check(&document, "ThreeVotes", "BackedAgreement", Some(LIMIT))
            .unwrap()
            .outcome,
        Outcome::Violation
    );
    assert!(matches!(
        check_induction(&document, "ThreeVotes", "BackedAgreement", LIMIT)
            .unwrap()
            .outcome,
        InductionOutcome::NonInductive { .. },
    ));
    let trace = encode_trace(&ordinary).unwrap();
    let witness = replay(&document, &trace, Some(LIMIT)).unwrap().witness;
    assert_eq!(Some(witness.steps.len()), explore(2).2);
    let mut state = Votes::default();
    state.assert_state(&witness.initial);
    for step in witness.steps {
        let vote = match step.arguments.as_slice() {
            [] => None,
            [arg] if arg.name == "one" => match arg.value {
                Value::Bool(one) => Some(one),
                ref wrong => panic!("unexpected vote {wrong:?}"),
            },
            wrong => panic!("unexpected arguments {wrong:?}"),
        };
        state = state
            .edges(2)
            .into_iter()
            .find_map(|(action, choice, next)| {
                (action == step.action && choice == vote).then_some(next)
            })
            .expect("edge absent from independent oracle");
        state.assert_state(&step.destination);
    }
    assert_eq!(state.decided, 3);
}
