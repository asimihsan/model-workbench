use model_workbench::{
    Binding, DiagnosticKind, ObservedObligation, ResponseObservationLimits, SessionCall,
    SessionError, SessionModel, Value, prepare,
};

use super::LIMIT;

const DELIVERY: &str = include_str!("../../../../examples/delivery-policy/order_delivery.model");

#[test]
fn equal_delivery_states_can_have_different_outstanding_obligations() {
    let source = DELIVERY.replace(
        "  temporal DeliveredAfterAcceptance",
        r#"
  // A forgotten order can leave exactly the same state as a new order.
  action forgetAndReset(o: Order) when status[o] == Accepted {
    status := put(status, o, Placed)
  }
  invariant Defined = true
  check Defined in BestEffort
  temporal Immediate = all o in Order:
    always((status[o] == Placed) implies eventually(status[o] == Placed))
  check Immediate in BestEffort
  temporal DeliveredAfterAcceptance"#,
    );
    let document = prepare(&source).unwrap();
    let model = SessionModel::prepare(&document, "BestEffort", "Defined").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let parcel = Value::atom("Order", "parcel");
    let ground = [Binding::new("o", parcel.clone())];
    let call = |name| SessionCall::new(name, ground.clone());
    let accepted_and_forgotten = [call("accept"), call("forgetAndReset")];
    let start = instance.run(None, &[], LIMIT).unwrap();
    let forgotten = instance.run(None, &accepted_and_forgotten, LIMIT).unwrap();
    assert!(forgotten.failure.is_none());
    assert_eq!(
        start.prefix.initial,
        forgotten.prefix.steps[1].transition.destination
    );
    let limits = ResponseObservationLimits {
        replay_work: LIMIT,
        observation_work: LIMIT,
    };
    let observe = |prefix| {
        instance
            .observe_response(
                &document,
                prefix,
                "DeliveredAfterAcceptance",
                &ground,
                limits,
            )
            .unwrap()
    };
    assert!(observe(&start.prefix).obligations.is_empty());
    let pending = observe(&forgotten.prefix);
    assert!(!pending.cutoff);
    assert_eq!(pending.observed_states, 3);
    assert_eq!(pending.grounding, Some(ground.to_vec()));
    assert_eq!(
        pending.obligations,
        [ObservedObligation {
            triggered_at: 1,
            responded_at: None
        }]
    );

    let mut calls = accepted_and_forgotten.to_vec();
    calls.push(call("accept"));
    calls.push(call("attempt").choosing(vec![Binding::new(
        "status",
        Value::Map(vec![(parcel, Value::atom("Status", "Delivered"))]),
    )]));
    let delivered = instance.run(None, &calls, LIMIT).unwrap();
    assert!(delivered.failure.is_none());
    let observed = observe(&delivered.prefix);
    assert!(!observed.cutoff);
    assert_eq!(
        observed.obligations,
        [
            ObservedObligation {
                triggered_at: 1,
                responded_at: Some(4)
            },
            ObservedObligation {
                triggered_at: 3,
                responded_at: Some(4)
            },
        ]
    );
    let cut = instance
        .observe_response(
            &document,
            &delivered.prefix,
            "DeliveredAfterAcceptance",
            &ground,
            ResponseObservationLimits {
                observation_work: observed.observation_work - 1,
                ..limits
            },
        )
        .unwrap();
    assert!(cut.cutoff);
    assert_eq!(cut.observed_states, 4);
    assert_eq!(
        cut.obligations,
        [
            ObservedObligation {
                triggered_at: 1,
                responded_at: None
            },
            ObservedObligation {
                triggered_at: 3,
                responded_at: None
            },
        ]
    );
    let exact = instance
        .observe_response(
            &document,
            &delivered.prefix,
            "DeliveredAfterAcceptance",
            &ground,
            ResponseObservationLimits {
                observation_work: observed.observation_work,
                replay_work: observed.replay_work,
            },
        )
        .unwrap();
    assert_eq!(exact, observed);

    let immediate = instance
        .observe_response(&document, &start.prefix, "Immediate", &ground, limits)
        .unwrap();
    assert_eq!(
        immediate.obligations,
        [ObservedObligation {
            triggered_at: 0,
            responded_at: Some(0)
        }]
    );
    let wrong_name = [Binding::new("other", Value::atom("Order", "parcel"))];
    assert!(matches!(
        instance.observe_response(&document, &start.prefix, "Immediate", &wrong_name, limits),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Input
    ));
    let wrong_sort = [Binding::new("o", Value::atom("Status", "Placed"))];
    assert!(matches!(
        instance.observe_response(&document, &start.prefix, "Immediate", &wrong_sort, limits),
        Err(SessionError::Diagnostic(error))
            if error.kind == DiagnosticKind::Input && error.message.contains("TypeMismatch")
    ));
    let other_source = prepare(&format!("{source}\n// Different source identity.\n")).unwrap();
    assert!(matches!(
        instance.observe_response(&other_source, &start.prefix, "Immediate", &ground, limits),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::InvalidReplay
    ));
    let mut other_pin = start.prefix;
    let binding = other_pin
        .instance
        .bindings
        .iter_mut()
        .find(|binding| binding.name == "mayForget")
        .unwrap();
    binding.value = Value::Bool(false);
    assert!(matches!(
        instance.observe_response(&document, &other_pin, "Immediate", &ground, limits),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::InvalidReplay
    ));
}

#[test]
fn a_partial_response_is_evaluated_only_when_a_response_is_owed() {
    let document = prepare(
        r#"
model LazyResponse {
  var pending: Bool
  const queue: Seq<Bool, 1>
  init { not pending }
  action request() when not pending { pending := true }
  invariant Defined = true
  temporal Responds = always(pending implies eventually(head(queue)))
  scenario S { bind queue = [] }
  check Defined in S
  check Responds in S
}
"#,
    )
    .unwrap();
    let model = SessionModel::prepare(&document, "S", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let limits = ResponseObservationLimits {
        replay_work: LIMIT,
        observation_work: LIMIT,
    };
    let initial = bound.run(None, &[], LIMIT).unwrap();
    let result = bound
        .observe_response(&document, &initial.prefix, "Responds", &[], limits)
        .unwrap();
    assert!(result.obligations.is_empty());
    let pending = bound
        .run(None, &[SessionCall::new("request", [])], LIMIT)
        .unwrap();
    assert!(pending.failure.is_none());
    assert!(matches!(
        bound.observe_response(&document, &pending.prefix, "Responds", &[], limits),
        Err(SessionError::Diagnostic(error))
            if error.kind == DiagnosticKind::Evaluation && error.message.contains("EmptyHead")
    ));
}
