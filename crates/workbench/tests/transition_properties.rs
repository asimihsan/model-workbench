use model_workbench::{
    DiagnosticKind, Judgement, Outcome, QueryKind, Value, check, describe, encode_trace, prepare,
    replay,
};

const SOURCE: &str = include_str!("fixtures/step_property.model");

#[test]
fn one_step_and_history_properties_agree_and_the_regression_revisits_a_position() {
    let document = prepare(SOURCE).unwrap();
    for query in describe(&document).unwrap().queries {
        let result = check(&document, &query.scenario, &query.property, None).unwrap();
        assert_eq!(result.judgement(), Some(Judgement::Met));
        if query.property == "NeverBack" {
            assert_eq!(query.kind, QueryKind::TransitionInvariant);
        }
        if result.outcome == Outcome::Violation {
            let trace = encode_trace(&result).unwrap();
            let replayed = replay(&document, &trace, None).unwrap();
            assert_eq!(Some(&replayed.witness), result.witness.as_ref());
            assert_eq!(
                replayed
                    .witness
                    .steps
                    .iter()
                    .map(|step| step.action.as_str())
                    .collect::<Vec<_>>(),
                ["advances", "late"]
            );
        }
    }
    let mut wrong_binding = check(&document, "Broken", "NeverBack", None).unwrap();
    let final_edge = wrong_binding
        .witness
        .as_mut()
        .unwrap()
        .steps
        .last_mut()
        .unwrap();
    assert_eq!(final_edge.arguments[0].value, Value::Bool(true));
    final_edge.arguments[0].value = Value::Bool(false);
    let forged = encode_trace(&wrong_binding).unwrap();
    assert_eq!(
        replay(&document, &forged, None).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
    let state_only = SOURCE.replace("action invariant NeverBack", "invariant NeverBack");
    let error = check(&prepare(&state_only).unwrap(), "Safe", "NeverBack", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.span.is_some());
    assert!(
        error
            .message
            .contains("relational actions and action invariants")
    );
}

#[test]
fn partial_step_properties_only_run_on_legal_named_edges() {
    const EXPRESSION: &str = "head(queue)";
    let source = r"
model Partial {
    const enabled: Bool
    var queue: Seq<Bool, 1>
    init { queue == [] }
    action wait() when enabled { queue := queue }
    action invariant Safe = head(queue)
    scenario Empty { bind enabled = false }
    scenario Named { bind enabled = true }
    check Safe in Empty
    check Safe in Named
}";
    let document = prepare(source).unwrap();
    assert_eq!(
        check(&document, "Empty", "Safe", None).unwrap().outcome,
        Outcome::Holds
    );
    let error = check(&document, "Named", "Safe", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Evaluation);
    assert!(error.message.contains("EmptyHead"));
    let start = source.find(EXPRESSION).unwrap();
    assert_eq!(error.span, Some(start..start + EXPRESSION.len()));

    let broken_guard = source.replace("when enabled", "when head(queue)");
    let document = prepare(&broken_guard).unwrap();
    let error = check(&document, "Named", "Safe", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Evaluation);
    assert!(
        error.span.is_none(),
        "an action error must not point to the property"
    );
}
