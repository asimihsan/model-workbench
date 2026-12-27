// SPDX-License-Identifier: MPL-2.0

use model_workbench::{
    DiagnosticKind, Outcome, STUTTER_ACTION, Value, check, encode_trace, prepare, replay,
};

const SOURCE: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");
const PROPERTY: &str = "DeliveredAfterAcceptance";

#[test]
fn independent_order_graphs_match_the_product_of_local_graphs() {
    for (names, orders) in [
        ("parcel", 1),
        ("parcel, crate", 2),
        ("parcel, crate, box", 3),
    ] {
        let source = SOURCE.replace(
            "scope Order = {parcel}",
            &format!("scope Order = {{{names}}}"),
        );
        let document = prepare(&source).unwrap();
        for (scenario, outcome, local) in [
            ("BestEffort", Outcome::Violation, 5_u64),
            ("ScheduledRetry", Outcome::Violation, 5),
            ("NeverForget", Outcome::Holds, 4),
        ] {
            let report = check(&document, scenario, PROPERTY, Some(20_000_000)).unwrap();
            assert_eq!(report.outcome, outcome, "{scenario}, {orders} orders");
            // The local graph has one edge leaving Placed, two or three leaving
            // Accepted, and one leaving RetryQueued. Named edges change only one order.
            let states = local.pow(orders);
            assert_eq!(report.stats.states, states);
            assert_eq!(report.stats.named_edges, u64::from(orders) * states);
            if outcome == Outcome::Violation {
                let trace = encode_trace(&report).unwrap();
                let verified = replay(&document, &trace, None).unwrap();
                assert_eq!(verified.lasso.unwrap().grounding.len(), 1);
            }
        }
    }
}

#[test]
fn replay_distinguishes_destinations_of_one_grounded_delivery_attempt() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, retry_can_wait) in [("BestEffort", true), ("ScheduledRetry", false)] {
        let mut report = check(&document, scenario, PROPERTY, None).unwrap();
        assert_eq!(report.outcome, Outcome::Violation);
        let lasso = report.lasso.as_ref().unwrap();
        assert_eq!((lasso.trigger, lasso.loop_start), (1, 2));
        let witness = report.witness.as_ref().unwrap();
        assert_eq!(
            witness
                .steps
                .iter()
                .map(|step| step.action.as_str())
                .collect::<Vec<_>>(),
            ["accept", "attempt", STUTTER_ACTION]
        );
        assert_eq!(
            witness.steps[1].arguments[0].value,
            lasso.grounding[0].value
        );

        for (status, rejection) in [
            ("RetryQueued", (!retry_can_wait).then_some("invalid lasso")),
            ("Forgotten", None),
            ("Delivered", Some("invalid lasso")),
            ("Placed", Some("invalid witness edge 2")),
        ] {
            for step in &mut report.witness.as_mut().unwrap().steps[1..] {
                let Value::Map(orders) = &mut step.destination[0].value else {
                    panic!("expected an order status map");
                };
                let [(_, Value::Atom(atom))] = orders.as_mut_slice() else {
                    panic!("expected one order status atom");
                };
                atom.name = status.to_owned();
            }
            let trace = encode_trace(&report).unwrap();
            match rejection {
                None => {
                    let replayed = replay(&document, &trace, None).unwrap();
                    assert_eq!(&replayed.witness, report.witness.as_ref().unwrap());
                }
                Some(message) => {
                    let error = replay(&document, &trace, None).unwrap_err();
                    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
                    assert!(error.message.contains(message), "{}", error.message);
                }
            }
        }
    }
}
