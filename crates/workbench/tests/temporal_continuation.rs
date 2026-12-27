// SPDX-License-Identifier: MPL-2.0

use model_workbench::{
    Atom, Binding, ContinuationOutcome, DiagnosticKind, Document, Instance, Lasso, Outcome,
    ReplayOptions, STUTTER_ACTION, Step, TemporalContinuationRequest, TemporalContinuationSession,
    Value, Witness, check, continue_temporal, encode_trace, prepare, replay,
};

const ORDERS: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");
const DELIVERY: &str = include_str!("../../../examples/delivery-policy/delivery.model");
const PROPERTY: &str = "DeliveredAfterAcceptance";

fn move_order(mut step: Step, status: &str) -> Step {
    let Value::Map(orders) = &mut step.destination[0].value else {
        panic!("expected an order map");
    };
    let [(_, Value::Atom(current))] = orders.as_mut_slice() else {
        panic!("expected a single order with a status");
    };
    current.name = status.into();
    step
}

fn source_trace(document: &Document, scenario: &str, property: &str) -> (Vec<u8>, Instance) {
    let report = check(document, scenario, property, None).unwrap();
    assert_eq!(report.outcome, Outcome::Violation);
    (encode_trace(&report).unwrap(), report.instance.unwrap())
}

#[test]
fn delivery_of_the_other_order_keeps_this_orders_obligation_pending() {
    let document =
        prepare(&ORDERS.replace("scope Order = {parcel}", "scope Order = {parcel, crate}"))
            .unwrap();
    let scenario = "ScheduledRetry";
    let atom = |sort: &str, name: &str| {
        Value::Atom(Atom {
            sort: sort.into(),
            name: name.into(),
        })
    };
    let order = |name: &str| atom("Order", name);
    let state = |parcel: &str, crate_: &str| {
        vec![Binding {
            name: "status".into(),
            value: Value::Map(vec![
                (order("crate"), atom("Status", crate_)),
                (order("parcel"), atom("Status", parcel)),
            ]),
        }]
    };
    let step = |action: &str, o: &str, parcel: &str, crate_: &str| Step {
        action: action.into(),
        arguments: vec![Binding {
            name: "o".into(),
            value: order(o),
        }],
        destination: state(parcel, crate_),
    };
    let delivered_other = step("attempt", "crate", "Accepted", "Delivered");
    let mut report = check(&document, scenario, PROPERTY, None).unwrap();
    report.witness = Some(Witness {
        initial: state("Placed", "Placed"),
        steps: vec![
            step("accept", "parcel", "Accepted", "Placed"),
            step("accept", "crate", "Accepted", "Accepted"),
            delivered_other.clone(),
            step("attempt", "parcel", "Forgotten", "Delivered"),
            Step {
                action: STUTTER_ACTION.into(),
                arguments: vec![],
                destination: state("Forgotten", "Delivered"),
            },
        ],
    });
    report.lasso = Some(Lasso {
        trigger: 1,
        loop_start: 4,
        grounding: vec![Binding {
            name: "o".into(),
            value: order("parcel"),
        }],
    });
    let trace = encode_trace(&report).unwrap();
    let original = replay(&document, &trace, None).unwrap();
    let request = TemporalContinuationRequest {
        trace: &trace,
        scenario,
        property: PROPERTY,
        instance: &original.instance,
        through: 2,
        selected: &delivered_other,
    };
    let continued = continue_temporal(&document, &request, &ReplayOptions::default()).unwrap();
    let ContinuationOutcome::FairFailure { trace } = continued.outcome else {
        panic!("delivering the crate must not discharge the parcel");
    };
    let after = replay(&document, &trace, None).unwrap();
    assert_eq!(&after.witness.steps[..3], &original.witness.steps[..3]);
    assert_eq!(
        after.lasso.unwrap().grounding,
        original.lasso.unwrap().grounding
    );

    report.lasso.as_mut().unwrap().grounding[0].value = order("crate");
    let retargeted = encode_trace(&report).unwrap();
    let invalid = continue_temporal(
        &document,
        &TemporalContinuationRequest {
            trace: &retargeted,
            ..request
        },
        &ReplayOptions::default(),
    )
    .unwrap_err();
    assert_eq!(invalid.kind, DiagnosticKind::InvalidReplay);
}

#[test]
fn branch_guarantee_uses_the_original_order_and_remains_local_to_the_prefix() {
    let document = prepare(ORDERS).unwrap();
    for (scenario, retry_can_wait) in [("BestEffort", true), ("ScheduledRetry", false)] {
        let (trace, instance) = source_trace(&document, scenario, PROPERTY);
        let before = replay(&document, &trace, None).unwrap();
        let attempt = &before.witness.steps[1];
        let options = ReplayOptions::default();
        let mut session =
            TemporalContinuationSession::new(&document, scenario, PROPERTY, options.storage)
                .unwrap();
        for (target, may_fail) in [
            ("Delivered", false),
            ("RetryQueued", retry_can_wait),
            ("Forgotten", true),
            ("Placed", false),
        ] {
            let selected = move_order(attempt.clone(), target);
            let request = TemporalContinuationRequest {
                trace: &trace,
                scenario,
                property: PROPERTY,
                instance: &instance,
                through: 1,
                selected: &selected,
            };
            let report = continue_temporal(&document, &request, &options).unwrap();
            assert_eq!(session.check(&request, None).unwrap(), report);
            for limit in [report.work - 1, report.work] {
                let limited = ReplayOptions {
                    work_limit: Some(limit),
                    ..options.clone()
                };
                assert_eq!(
                    session.check(&request, Some(limit)).unwrap(),
                    continue_temporal(&document, &request, &limited).unwrap(),
                );
            }
            if may_fail {
                let ContinuationOutcome::FairFailure { trace } = report.outcome else {
                    panic!("{scenario}/{target} must allow a fair failure");
                };
                let after = replay(&document, &trace, None).unwrap();
                assert_eq!(after.instance, instance);
                assert_eq!(after.witness.initial, before.witness.initial);
                assert_eq!(after.witness.steps[0], before.witness.steps[0]);
                assert_eq!(after.witness.steps[1], selected);
                assert_eq!(
                    after.lasso.as_ref().unwrap().grounding,
                    before.lasso.as_ref().unwrap().grounding
                );
                assert_eq!(
                    after.lasso.as_ref().unwrap().trigger,
                    before.lasso.as_ref().unwrap().trigger
                );
            } else {
                assert_eq!(
                    report.outcome,
                    match target {
                        "Delivered" => ContinuationOutcome::Discharged,
                        "RetryQueued" => ContinuationOutcome::NoFairFailure,
                        _ => ContinuationOutcome::Disabled,
                    }
                );
            }
        }
        assert_eq!(session.graph_stats().builds, 1);
        let previous = session.graph_stats();
        assert!(previous.hits >= 3);
        let wrong_scenario = if retry_can_wait {
            "ScheduledRetry"
        } else {
            "BestEffort"
        };
        let invalid = TemporalContinuationRequest {
            trace: &trace,
            scenario: wrong_scenario,
            property: PROPERTY,
            instance: &instance,
            through: 1,
            selected: attempt,
        };
        assert_eq!(
            session.check(&invalid, None).unwrap_err().kind,
            DiagnosticKind::InvalidReplay
        );
        assert_eq!(session.graph_stats(), previous);
        let request = TemporalContinuationRequest {
            trace: &trace,
            scenario,
            property: PROPERTY,
            instance: &instance,
            through: 0,
            selected: &before.witness.steps[0],
        };
        let report = continue_temporal(&document, &request, &ReplayOptions::default()).unwrap();
        assert_eq!(report.outcome, ContinuationOutcome::NotYetTriggered);
    }
}

#[test]
fn source_selection_scope_and_prefix_are_checked_before_search() {
    let document = prepare(ORDERS).unwrap();
    let (trace, instance) = source_trace(&document, "ScheduledRetry", PROPERTY);
    let before = replay(&document, &trace, None).unwrap();
    let selected = move_order(before.witness.steps[1].clone(), "RetryQueued");
    let request = TemporalContinuationRequest {
        trace: &trace,
        scenario: "ScheduledRetry",
        property: PROPERTY,
        instance: &instance,
        through: 1,
        selected: &selected,
    };
    let edited = prepare(&format!("{ORDERS}\n")).unwrap();
    let invalid = |document: &Document, request: &TemporalContinuationRequest<'_>| {
        let error = continue_temporal(document, request, &ReplayOptions::default()).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    };
    invalid(&edited, &request);
    invalid(
        &document,
        &TemporalContinuationRequest {
            scenario: "BestEffort",
            ..request
        },
    );
    let mut wrong_arguments = selected.clone();
    wrong_arguments.arguments[0].value = Value::Bool(true);
    invalid(
        &document,
        &TemporalContinuationRequest {
            selected: &wrong_arguments,
            ..request
        },
    );
    let mut wrong_destination = selected.clone();
    wrong_destination.destination[0].value = Value::Bool(true);
    invalid(
        &document,
        &TemporalContinuationRequest {
            selected: &wrong_destination,
            ..request
        },
    );
    let mut wrong_scope = instance.clone();
    wrong_scope.scope.get_mut("Order").unwrap()[0] = "different".into();
    invalid(
        &document,
        &TemporalContinuationRequest {
            instance: &wrong_scope,
            ..request
        },
    );
    let mut wrong_pin = instance.clone();
    wrong_pin.bindings[0].value = Value::Bool(false);
    invalid(
        &document,
        &TemporalContinuationRequest {
            instance: &wrong_pin,
            ..request
        },
    );
    invalid(
        &document,
        &TemporalContinuationRequest {
            through: before.witness.steps.len() + 1,
            ..request
        },
    );

    let mut bad_witness = check(&document, "ScheduledRetry", PROPERTY, None).unwrap();
    bad_witness.witness.as_mut().unwrap().steps[0] = selected.clone();
    let rehashed = encode_trace(&bad_witness).unwrap();
    invalid(
        &document,
        &TemporalContinuationRequest {
            trace: &rehashed,
            ..request
        },
    );
    let mut bad_grounding = check(&document, "ScheduledRetry", PROPERTY, None).unwrap();
    bad_grounding.lasso.as_mut().unwrap().grounding[0].value = Value::Bool(true);
    let rehashed = encode_trace(&bad_grounding).unwrap();
    invalid(
        &document,
        &TemporalContinuationRequest {
            trace: &rehashed,
            ..request
        },
    );

    let mut without_lasso = check(&document, "ScheduledRetry", PROPERTY, None).unwrap();
    without_lasso.lasso = None;
    let finite = encode_trace(&without_lasso).unwrap();
    invalid(
        &document,
        &TemporalContinuationRequest {
            trace: &finite,
            ..request
        },
    );

    let complete = continue_temporal(&document, &request, &ReplayOptions::default()).unwrap();
    assert_eq!(complete.outcome, ContinuationOutcome::NoFairFailure);
    for work_limit in [0, complete.work - 1, complete.work] {
        let options = ReplayOptions {
            work_limit: Some(work_limit),
            ..Default::default()
        };
        let report = continue_temporal(&document, &request, &options).unwrap();
        assert_eq!(
            report.outcome,
            if work_limit == complete.work {
                ContinuationOutcome::NoFairFailure
            } else {
                ContinuationOutcome::Cutoff
            }
        );
    }
}

#[test]
fn canonical_delivery_policy_admits_instant_delivery_but_keeps_the_loss_path() {
    let document = prepare(DELIVERY).unwrap();
    let scenario = "BypassAndLoss";
    let property = "Delivered";
    let (trace, instance) = source_trace(&document, scenario, property);
    let verified = replay(&document, &trace, None).unwrap();
    let loss = &verified.witness.steps[0];
    assert_eq!(loss.action, "lose");
    let mut delivered = loss.clone();
    delivered.action = "deliver".into();
    let Value::Atom(status) = &mut delivered.destination[0].value else {
        panic!("expected a delivery status");
    };
    status.name = "Done".into();
    for (selected, expected) in [
        (loss, None),
        (&delivered, Some(ContinuationOutcome::Discharged)),
    ] {
        let report = continue_temporal(
            &document,
            &TemporalContinuationRequest {
                trace: &trace,
                scenario,
                property,
                instance: &instance,
                through: 0,
                selected,
            },
            &ReplayOptions::default(),
        )
        .unwrap();
        if let Some(expected) = expected {
            assert_eq!(report.outcome, expected);
        } else {
            let ContinuationOutcome::FairFailure { trace } = report.outcome else {
                panic!("the loss branch must still have a fair failure");
            };
            replay(&document, &trace, None).unwrap();
        }
    }
}

#[test]
fn elaboration_cutoff_remains_a_zero_work_continuation_report() {
    let nested = format!("{}true{}", "(".repeat(100), ")".repeat(100));
    let source = ORDERS.replace(
        "  check DeliveredAfterAcceptance in BestEffort",
        &format!("  temporal Deep = always(({nested}) implies eventually(false))\n  check Deep in BestEffort\n  check DeliveredAfterAcceptance in BestEffort"),
    );
    let document = prepare(&source).unwrap();
    let scenario = "BestEffort";
    let mut original = check(&document, scenario, PROPERTY, None).unwrap();
    original.selection.property = "Deep".into();
    let trace = encode_trace(&original).unwrap();
    let request = TemporalContinuationRequest {
        trace: &trace,
        scenario,
        property: "Deep",
        instance: original.instance.as_ref().unwrap(),
        through: 1,
        selected: &original.witness.as_ref().unwrap().steps[1],
    };
    let report = continue_temporal(&document, &request, &ReplayOptions::default()).unwrap();
    assert_eq!(report.outcome, ContinuationOutcome::Cutoff);
    assert_eq!(report.work, 0);
}
