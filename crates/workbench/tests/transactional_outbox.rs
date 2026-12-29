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

#[cfg(feature = "behavioral-reduction-study")]
#[test]
fn projected_checks_keep_distinct_outbox_failure_mechanisms() {
    use model_workbench::check_reduced_safety;

    let document = prepare(SOURCE).unwrap();
    for (scenario, property, atomic, deduplicate, failure) in [
        (
            "SplitWrite",
            "NoticeRecoverable",
            false,
            true,
            stranded as fn(&Order) -> bool,
        ),
        ("Outbox", "NoticeRecoverable", true, false, stranded),
        ("Outbox", "AtMostOnce", true, false, |order| {
            order.applied > 1
        }),
        ("Deduplicated", "AtMostOnce", true, true, |order| {
            order.applied > 1
        }),
    ] {
        let next = |state: &Order| successors(state, atomic, deduplicate);
        let (reachable, edges) = graph(INITIAL, next);
        let shallowest = reachable
            .iter()
            .filter_map(|(state, depth)| failure(state).then_some(*depth))
            .min();
        let label = format!("{scenario}/{property}");
        let projected = check_reduced_safety(&document, scenario, property, &[], 5_000_000, true)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        assert!(projected.projection.cutoff.is_none(), "{label}");
        if let Some(depth) = shallowest {
            assert_eq!(projected.outcome().unwrap(), Outcome::Violation, "{label}");
            assert!(projected.projection.replay_work > 0, "{label}");
            let bytes = projected.trace.unwrap().unwrap();
            let receipt = replay(&document, &bytes, None).unwrap();
            assert_eq!(receipt.selection.scenario, scenario);
            assert_eq!(receipt.selection.property, property);
            assert_eq!(receipt.witness.steps.len(), depth, "{label}");
            let endpoint = validate(
                &receipt.witness,
                INITIAL,
                decode,
                |_| panic!("no action arguments"),
                next,
            );
            assert!(failure(&endpoint), "{label}");
        } else {
            assert_eq!(projected.outcome().unwrap(), Outcome::Holds, "{label}");
            assert!(projected.trace.is_none(), "{label}");
            assert!(
                projected.projection.stats.states <= reachable.len(),
                "{label}"
            );
            assert!(projected.projection.stats.named_edges <= edges, "{label}");
        }

        let stopped = check_reduced_safety(&document, scenario, property, &[], 0, true).unwrap();
        assert_eq!(stopped.outcome().unwrap(), Outcome::Cutoff, "{label}");
        assert!(stopped.trace.is_none(), "{label}");
    }
}

#[cfg(all(
    feature = "behavioral-reduction-study",
    feature = "shared-safety-study"
))]
#[test]
fn shared_outbox_checks_retain_their_own_verdict_charges_and_trace() {
    use model_workbench::{check_reduced_safety, try_check_shared_reduced_safety};

    let document = prepare(SOURCE).unwrap();
    let properties = ["NoticeRecoverable", "AtMostOnce"];
    let shared =
        try_check_shared_reduced_safety(&document, "Outbox", &properties, 5_000_000, true).unwrap();
    assert_eq!(shared.rows.len(), properties.len());
    assert_eq!(shared.traversals.len(), 1);
    assert_eq!(shared.traversals[0].requests, [0, 1]);
    let physical_edges = shared.traversals[0].named_edges;
    let mut isolated_edges = 0;
    let mut longest = 0;
    for (row, property) in shared.rows.into_iter().zip(properties) {
        let shared = row.unwrap();
        let isolated =
            check_reduced_safety(&document, "Outbox", property, &[], 5_000_000, true).unwrap();
        assert_eq!(
            shared.outcome().unwrap(),
            isolated.outcome().unwrap(),
            "{property}"
        );
        assert_eq!(
            shared.projection.stats, isolated.projection.stats,
            "{property}"
        );
        assert_eq!(
            shared.projection.analysis_work, isolated.projection.analysis_work,
            "{property}"
        );
        assert_eq!(
            shared.projection.replay_work, isolated.projection.replay_work,
            "{property}"
        );
        assert_eq!(
            shared.trace.transpose().unwrap(),
            isolated.trace.transpose().unwrap(),
            "{property}"
        );
        let named_edges = isolated.projection.stats.named_edges;
        isolated_edges += named_edges;
        longest = longest.max(named_edges);
    }
    assert_eq!(physical_edges, longest);
    assert!(physical_edges < isolated_edges);
}
