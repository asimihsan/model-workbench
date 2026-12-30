// SPDX-License-Identifier: MPL-2.0
use std::collections::{BTreeMap, VecDeque};

use model_workbench::{
    BehaviorPath, ContrastAssessment, ContrastOptions, Document, Outcome, STUTTER_ACTION,
    State as ModelState, Value, Witness, assess_behavior_contrast, check, encode_trace, prepare,
    replay,
};
use model_workbench_protocol::state_field;

const SOURCE: &str = include_str!("../../../examples/session-reads/session_reads.model");

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Read {
    Idle,
    Pending,
    Fresh,
    Stale,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    posted: bool,
    routed: bool,
    copied: bool,
    author: Read,
    visitor: Read,
}

const INITIAL: State = State {
    posted: false,
    routed: false,
    copied: false,
    author: Read::Idle,
    visitor: Read::Idle,
};

#[derive(Clone, Copy)]
struct Policy {
    fence_author: bool,
    fence_visitor: bool,
    copy: bool,
    fair_copy: bool,
}

impl Policy {
    // Direct transition relation for one acknowledged write and one read per session.
    fn successors(self, state: State) -> Vec<(&'static str, State)> {
        let mut next = Vec::new();
        if !state.posted {
            next.push((
                "publish",
                State {
                    posted: true,
                    ..state
                },
            ));
            return next;
        }
        if self.copy && !state.copied {
            next.push((
                "copyVersion",
                State {
                    copied: true,
                    ..state
                },
            ));
        }
        if !state.routed {
            next.push((
                "failover",
                State {
                    routed: true,
                    ..state
                },
            ));
            return next;
        }
        let reply = if state.copied {
            Read::Fresh
        } else {
            Read::Stale
        };
        match state.author {
            Read::Idle => next.push((
                "requestAuthor",
                State {
                    author: Read::Pending,
                    ..state
                },
            )),
            Read::Pending if state.copied || !self.fence_author => next.push((
                "answerAuthor",
                State {
                    author: reply,
                    ..state
                },
            )),
            _ => {}
        }
        match state.visitor {
            Read::Idle => next.push((
                "requestVisitor",
                State {
                    visitor: Read::Pending,
                    ..state
                },
            )),
            Read::Pending if state.copied || !self.fence_visitor => next.push((
                "answerVisitor",
                State {
                    visitor: reply,
                    ..state
                },
            )),
            _ => {}
        }
        next
    }

    fn can_strand_author(self, state: State) -> bool {
        // All named steps are one-way, so an infinite execution eventually stutters.
        state.author == Read::Pending
            && !self.successors(state).iter().any(|(name, _)| {
                *name == "answerAuthor" || (self.fair_copy && *name == "copyVersion")
            })
    }
}

const IMMEDIATE: Policy = Policy {
    fence_author: false,
    fence_visitor: false,
    copy: false,
    fair_copy: false,
};
const SESSION: Policy = Policy {
    fence_author: true,
    ..IMMEDIATE
};
const GLOBAL: Policy = Policy {
    fence_visitor: true,
    ..SESSION
};
const POSSIBLE: Policy = Policy {
    copy: true,
    ..SESSION
};
const SCHEDULED: Policy = Policy {
    fair_copy: true,
    ..POSSIBLE
};

fn graph(policy: Policy) -> (BTreeMap<State, usize>, usize) {
    let mut distances = BTreeMap::from([(INITIAL, 0)]);
    let mut queue = VecDeque::from([INITIAL]);
    let mut edges = 0;
    while let Some(state) = queue.pop_front() {
        let distance = distances[&state];
        for (_, dest) in policy.successors(state) {
            edges += 1;
            if let std::collections::btree_map::Entry::Vacant(slot) = distances.entry(dest) {
                slot.insert(distance + 1);
                queue.push_back(dest);
            }
        }
    }
    (distances, edges)
}

fn read_state(state: &ModelState) -> State {
    let flag = |name| match state_field(state, name) {
        Some(Value::Bool(value)) => *value,
        other => panic!("expected bool {name}, got {other:?}"),
    };
    let read = |name| match state_field(state, name) {
        Some(Value::Atom(atom)) if atom.sort == "Read" => match atom.name.as_str() {
            "Idle" => Read::Idle,
            "Pending" => Read::Pending,
            "Fresh" => Read::Fresh,
            "Stale" => Read::Stale,
            other => panic!("unexpected read {other}"),
        },
        other => panic!("expected read {name}, got {other:?}"),
    };
    State {
        posted: flag("posted"),
        routed: flag("onReplica"),
        copied: flag("copied"),
        author: read("author"),
        visitor: read("visitor"),
    }
}

fn verify_path(
    document: &Document,
    report: &model_workbench::CheckReport,
    policy: Policy,
) -> State {
    let witness: &Witness = report.witness.as_ref().unwrap();
    let verified = replay(document, &encode_trace(report).unwrap(), None).unwrap();
    assert_eq!(&verified.witness, witness);
    assert_eq!(verified.lasso, report.lasso);
    let mut state = read_state(&witness.initial);
    assert_eq!(state, INITIAL);
    for step in &witness.steps {
        assert!(step.arguments.is_empty());
        let destination = read_state(&step.destination);
        if step.action == STUTTER_ACTION {
            assert_eq!(state, destination);
        } else {
            assert!(
                policy
                    .successors(state)
                    .contains(&(step.action.as_str(), destination)),
                "unexpected edge {:?} via {} to {destination:?}",
                state,
                step.action
            );
        }
        state = destination;
    }
    if let Some(lasso) = &report.lasso {
        assert!(
            witness.steps[lasso.loop_start as usize..]
                .iter()
                .all(|step| step.action == STUTTER_ACTION)
        );
        assert!(policy.can_strand_author(state));
    }
    state
}

#[test]
fn session_safety_and_progress_agree_with_a_finite_recovery_graph() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, policy) in [
        ("Immediate", IMMEDIATE),
        ("SessionOnly", SESSION),
        ("Global", GLOBAL),
        ("CopyPossible", POSSIBLE),
        ("CopyScheduled", SCHEDULED),
    ] {
        let (states, edges) = graph(policy);
        let expected_stale = states
            .iter()
            .filter(|(state, _)| state.author == Read::Stale)
            .map(|(_, steps)| *steps)
            .min();
        let safety = check(&document, scenario, "ReadsOwnWrite", None).unwrap();
        if let Some(steps) = expected_stale {
            assert_eq!(safety.outcome, Outcome::Violation, "{scenario}");
            assert_eq!(steps, 4);
            assert_eq!(safety.witness.as_ref().unwrap().steps.len(), steps);
            assert_eq!(verify_path(&document, &safety, policy).author, Read::Stale);
        } else {
            assert_eq!(safety.outcome, Outcome::Holds, "{scenario}");
            assert_eq!(
                (safety.stats.states, safety.stats.named_edges),
                (states.len() as u64, edges as u64)
            );
        }

        let progress = check(&document, scenario, "AuthorGetsReply", None).unwrap();
        let stalled = states.keys().any(|&state| policy.can_strand_author(state));
        assert_eq!(
            progress.outcome,
            if stalled {
                Outcome::Violation
            } else {
                Outcome::Holds
            },
            "{scenario}"
        );
        if stalled {
            verify_path(&document, &progress, policy);
        }
    }
}

#[test]
fn the_session_floor_preserves_other_reads_and_blocks_the_same_stale_answer() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, policy, property) in [
        ("Immediate", IMMEDIATE, "VisitorReadsOld"),
        ("SessionOnly", SESSION, "VisitorReadsOld"),
        ("Global", GLOBAL, "VisitorReadsOld"),
        ("CopyPossible", POSSIBLE, "VisitorReadsOld"),
        ("CopyScheduled", SCHEDULED, "VisitorReadsOld"),
        ("SessionOnly", SESSION, "AuthorReadsNew"),
        ("CopyPossible", POSSIBLE, "AuthorReadsNew"),
    ] {
        let goal = |state: State| {
            if property == "VisitorReadsOld" {
                state.visitor == Read::Stale
            } else {
                state.author == Read::Fresh
            }
        };
        let (states, edges) = graph(policy);
        let distance = states
            .iter()
            .filter(|(state, _)| goal(**state))
            .map(|(_, steps)| *steps)
            .min();
        let found = check(&document, scenario, property, None).unwrap();
        if let Some(distance) = distance {
            assert_eq!(found.outcome, Outcome::Found);
            assert_eq!(found.witness.as_ref().unwrap().steps.len(), distance);
            assert!(goal(verify_path(&document, &found, policy)));
        } else {
            assert_eq!(found.outcome, Outcome::Unreachable);
            assert_eq!(
                (found.stats.states, found.stats.named_edges),
                (states.len() as u64, edges as u64)
            );
        }
    }

    let baseline = check(&document, "Immediate", "ReadsOwnWrite", None).unwrap();
    let trace = encode_trace(&baseline).unwrap();
    let contrast = assess_behavior_contrast(
        &document,
        "ReadsOwnWrite",
        "Immediate",
        "SessionOnly",
        &ContrastOptions {
            baseline_trace: Some(&trace),
            ..Default::default()
        },
    )
    .unwrap();
    let Some(ContrastAssessment::Behavior(assessment)) = contrast.assessment else {
        panic!("expected behavioral contrast");
    };
    let BehaviorPath::Blocked(blocked) = assessment.path else {
        panic!("expected the stale answer to be blocked");
    };
    assert_eq!(blocked.action, "answerAuthor");
    assert_eq!(
        contrast.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Holds
    );
}
