//! Check the outbox claims against an independent bounded transition machine.

#[path = "fixtures/teaching_graph.rs"]
pub mod oracle;

use model_workbench::{
    ContrastAssessment, ContrastOptions, ContrastStatus, Outcome, State, Value,
    assess_fairness_contrast_with_options, check, encode_trace, prepare, replay,
};
use oracle::{Edge, boolean, edge, graph, ordinal, validate, value};

const SOURCE: &str = include_str!("../../../examples/transactional-outbox/outbox.model");
const COUNTS: &[&str] = &["Zero", "One", "Two"];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Order {
    ordered: bool,
    saved: bool,
    unsaved: bool,
    up: bool,
    sent: bool,
    published: u8,
    queued: u8,
    applied: u8,
    duplicate: bool,
}

const INITIAL: Order = Order {
    ordered: false,
    saved: false,
    unsaved: false,
    up: true,
    sent: false,
    published: 0,
    queued: 0,
    applied: 0,
    duplicate: false,
};

fn successors(s: &Order, atomic: bool, deduplicate: bool) -> Vec<Edge<Order>> {
    let mut edges = Vec::new();
    let mut add = |action, target| edges.push(edge(action, &[], target));
    if s.up {
        if !s.ordered {
            add(
                "placeOrder",
                Order {
                    ordered: true,
                    saved: atomic,
                    unsaved: !atomic,
                    ..*s
                },
            );
        }
        if s.unsaved {
            add(
                "recordNotice",
                Order {
                    saved: true,
                    unsaved: false,
                    ..*s
                },
            );
        }
        if s.saved {
            if s.sent {
                add("markPublished", Order { saved: false, ..*s });
            } else if s.published < 2 {
                assert!(s.queued < 2);
                add(
                    "publish",
                    Order {
                        published: s.published + 1,
                        queued: s.queued + 1,
                        sent: true,
                        ..*s
                    },
                );
            }
        }
        if s.saved || s.unsaved {
            add(
                "crash",
                Order {
                    up: false,
                    unsaved: false,
                    sent: false,
                    ..*s
                },
            );
        }
    } else {
        add("restart", Order { up: true, ..*s });
    }
    if s.queued > 0 {
        add(
            "receive",
            Order {
                queued: s.queued - 1,
                applied: if deduplicate { 1 } else { s.applied + 1 },
                duplicate: s.duplicate || s.applied > 0,
                ..*s
            },
        );
    }
    edges
}

fn decode(state: &State) -> Order {
    let Value::Seq(notices) = value(state, "queue") else {
        panic!("expected a notice queue");
    };
    for notice in notices {
        assert_eq!(ordinal(notice, &["OrderPlaced"]), 0);
    }
    Order {
        ordered: boolean(state, "ordered"),
        saved: boolean(state, "outbox"),
        unsaved: boolean(state, "needsOutboxWrite"),
        up: boolean(state, "workerUp"),
        sent: boolean(state, "publishedThisRun"),
        published: ordinal(value(state, "publications"), COUNTS),
        queued: u8::try_from(notices.len()).unwrap(),
        applied: ordinal(value(state, "effects"), COUNTS),
        duplicate: boolean(state, "duplicateReceived"),
    }
}

fn stranded(order: &Order) -> bool {
    order.ordered && !order.saved && !order.unsaved && order.queued == 0 && order.applied == 0
}

#[test]
fn notices_can_be_lost_or_duplicated_at_different_crash_boundaries() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, atomic, deduplicate, property, witnessed, predicate) in [
        (
            "SplitWrite",
            false,
            true,
            "NoticeRecoverable",
            Outcome::Violation,
            stranded as fn(&Order) -> bool,
        ),
        (
            "Outbox",
            true,
            false,
            "NoticeRecoverable",
            Outcome::Violation,
            stranded,
        ),
        (
            "Outbox",
            true,
            false,
            "AtMostOnce",
            Outcome::Violation,
            |order| order.applied > 1,
        ),
        (
            "Deduplicated",
            true,
            true,
            "DuplicateReceived",
            Outcome::Found,
            |order| order.duplicate,
        ),
        (
            "Deduplicated",
            true,
            true,
            "AtMostOnce",
            Outcome::Violation,
            |order| order.applied > 1,
        ),
    ] {
        let next = |state: &Order| successors(state, atomic, deduplicate);
        let (states, edges) = graph(INITIAL, next);
        let report = check(&document, scenario, property, None).unwrap();
        if let Some(distance) = states
            .iter()
            .filter(|(state, _)| predicate(state))
            .map(|(_, depth)| *depth)
            .min()
        {
            assert_eq!(report.outcome, witnessed, "{scenario}/{property}");
            let witness = report.witness.as_ref().unwrap();
            assert_eq!(witness.steps.len(), distance);
            let endpoint = validate(
                witness,
                INITIAL,
                decode,
                |_| panic!("no action arguments"),
                next,
            );
            assert!(predicate(&endpoint));
            if property == "DuplicateReceived" {
                assert_eq!(
                    (endpoint.published, endpoint.applied, endpoint.queued),
                    (2, 1, 0)
                );
            }
            let trace = encode_trace(&report).unwrap();
            replay(&document, &trace, None).unwrap();
        } else {
            assert_eq!(report.outcome, Outcome::Holds, "{scenario}/{property}");
            assert_eq!(report.stats.states, states.len() as u64);
            assert_eq!(report.stats.named_edges, edges);
        }
    }
}

#[test]
fn scheduling_cannot_recover_a_notice_that_was_never_saved() {
    let document = prepare(SOURCE).unwrap();
    let report = check(&document, "SplitWrite", "EventuallyFulfilled", None).unwrap();
    assert_eq!(report.outcome, Outcome::Violation);
    let witness = report.witness.as_ref().unwrap();
    let lasso = report.lasso.as_ref().unwrap();
    let loop_states = &witness.steps[usize::try_from(lasso.loop_start).unwrap()..];
    assert!(!loop_states.is_empty());
    for step in loop_states {
        assert!(stranded(&decode(&step.destination)));
    }
    let trace = encode_trace(&report).unwrap();
    replay(&document, &trace, None).unwrap();
}

#[test]
fn stronger_send_scheduling_excludes_the_replayed_crash_loop() {
    let document = prepare(SOURCE).unwrap();
    let property = "EventuallyFulfilled";
    let weak = check(&document, "WeakRelay", property, None).unwrap();
    assert_eq!(weak.outcome, Outcome::Violation);
    let witness = weak.witness.as_ref().unwrap();
    let endpoint = validate(
        witness,
        INITIAL,
        decode,
        |_| panic!("no action arguments"),
        |state| successors(state, true, true),
    );
    assert!(endpoint.saved && endpoint.applied == 0);
    let bytes = encode_trace(&weak).unwrap();
    replay(&document, &bytes, None).unwrap();
    let contrast = assess_fairness_contrast_with_options(
        &document,
        property,
        "WeakRelay",
        "ScheduledRelay",
        &ContrastOptions {
            baseline_trace: Some(&bytes),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(contrast.status, ContrastStatus::Complete);
    assert_eq!(
        contrast.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Holds
    );
    let Some(ContrastAssessment::Lasso(assessment)) = contrast.assessment else {
        panic!("expected a fairness assessment");
    };
    let obligations = contrast.alternative.assumptions.unwrap().obligations;
    let rejected: Vec<_> = contrast
        .rule_evidence
        .unwrap()
        .into_iter()
        .filter(|row| assessment.rules[row.first_raw].rejects)
        .collect();
    assert_eq!(rejected.len(), 1);
    let rejection = &rejected[0];
    assert_eq!(obligations[rejection.obligation].action, "publish");
    let rule = &assessment.rules[rejection.first_raw];
    assert_eq!((rule.enabled_count, rule.satisfied_count), (1, 0));
}

#[test]
fn publishing_does_not_fulfill_an_order() {
    let document = prepare(SOURCE).unwrap();
    let unfulfilled = check(
        &document,
        "UnscheduledConsumer",
        "EventuallyFulfilled",
        None,
    )
    .unwrap();
    assert_eq!(unfulfilled.outcome, Outcome::Violation);
    let witness = unfulfilled.witness.as_ref().unwrap();
    let loop_start = usize::try_from(unfulfilled.lasso.as_ref().unwrap().loop_start).unwrap();
    let loop_steps = &witness.steps[loop_start..];
    assert!(!loop_steps.is_empty());
    for step in loop_steps {
        let pending = decode(&step.destination);
        assert!(pending.ordered && pending.published > 0 && pending.queued > 0);
        assert_eq!(pending.applied, 0);
    }
    let trace = encode_trace(&unfulfilled).unwrap();
    replay(&document, &trace, None).unwrap();

    let fulfilled = check(&document, "ScheduledRelay", "Fulfilled", None).unwrap();
    assert_eq!(fulfilled.outcome, Outcome::Found);
    let witness = fulfilled.witness.as_ref().unwrap();
    let endpoint = validate(
        witness,
        INITIAL,
        decode,
        |_| panic!("no action arguments"),
        |state| successors(state, true, true),
    );
    assert_eq!(witness.steps.last().unwrap().action, "receive");
    assert_eq!(endpoint.applied, 1);
    let trace = encode_trace(&fulfilled).unwrap();
    replay(&document, &trace, None).unwrap();
}
