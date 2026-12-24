use model_workbench::{
    DiagnosticKind, Outcome, check, check_instance, encode_trace, prepare, replay,
};

const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

#[test]
fn two_client_lock_separates_weak_and_strong_fairness() {
    let document = prepare(LOCK).unwrap();
    let weak = check(&document, "Weak", "NoStarvation", None).unwrap();
    assert_eq!(weak.outcome, Outcome::Violation);
    assert_eq!(weak.stats.states, 8);
    let lasso = weak.lasso.as_ref().unwrap();
    assert_eq!(lasso.grounding[0].name, "c");
    assert!(lasso.loop_start >= lasso.trigger);
    let bytes = encode_trace(&weak).unwrap();
    // The witness traverses the same loop states repeatedly. Each distinct
    // loop state needs one full successor scan within this budget.
    let replayed = replay(&document, &bytes, Some(6_000)).unwrap();
    assert_eq!(replayed.lasso, weak.lasso);
    assert_eq!(Some(replayed.witness), weak.witness);
    assert_eq!(
        replay(&document, &bytes, Some(replayed.work - 1))
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff
    );
    assert_eq!(
        encode_trace(&check(&document, "Weak", "NoStarvation", None).unwrap()).unwrap(),
        bytes
    );

    let strong = check(&document, "Strong", "NoStarvation", None).unwrap();
    assert_eq!(strong.outcome, Outcome::Holds);
    assert_eq!(strong.stats.states, 8);
    assert!(strong.witness.is_none());
    let cutoff = check(&document, "Strong", "NoStarvation", Some(1)).unwrap();
    assert_eq!(cutoff.outcome, Outcome::Cutoff);

    let waiting = LOCK.replace(
        "find reachable BothWaiting in Weak",
        "find reachable BothWaiting in Strong",
    );
    let waiting = prepare(&waiting).unwrap();
    assert_eq!(
        check(&waiting, "Strong", "BothWaiting", None)
            .unwrap()
            .outcome,
        Outcome::Found
    );
}

#[test]
fn response_predicates_short_circuit_and_temporal_checks_can_use_a_pin() {
    let document = prepare(
        "model M {
        const enabled: Bool
        const empty: Seq<Bool, 0>
        init { true }
        predicate Pick = not enabled
        temporal Live = always(enabled implies eventually(head(empty)))
        scenario S { bind empty = [] }
        find instance Pick in S check Live in S
    }",
    )
    .unwrap();
    assert_eq!(
        check(&document, "S", "Live", None).unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
    let mut instance = check(&document, "S", "Pick", None)
        .unwrap()
        .instance
        .unwrap();
    assert_eq!(
        check_instance(&document, "S", "Live", &instance, None)
            .unwrap()
            .outcome,
        Outcome::Holds
    );
    instance.bindings[0].value = model_workbench::Value::Bool(true);
    assert_eq!(
        check_instance(&document, "S", "Live", &instance, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::Evaluation
    );
}

#[test]
fn absent_instances_and_initial_states_are_distinct_in_temporal_checks() {
    for (declarations, expected) in [
        (
            "fact Impossible = false init { true }",
            DiagnosticKind::NoInstance,
        ),
        ("init { false }", DiagnosticKind::NoInitialState),
    ] {
        let source = format!(
            "model M {{ {declarations} temporal Live = always(true implies eventually(false)) scenario S {{}} check Live in S }}"
        );
        let document = prepare(&source).unwrap();
        assert_eq!(
            check(&document, "S", "Live", None).unwrap_err().kind,
            expected
        );
    }
}

#[test]
fn response_evaluation_reaches_only_states_with_an_active_obligation() {
    let source = "model M {
        const empty: Seq<Bool, 0>
        var x: Bool
        init { x }
        action clear() when x { x := false }
        temporal Live = always(x implies eventually(if x then true else head(empty)))
        scenario S { bind empty = [] }
        check Live in S
    }";
    let document = prepare(source).unwrap();
    let holds = check(&document, "S", "Live", None).unwrap();
    assert_eq!(holds.stats.states, 2);
    assert_eq!(holds.outcome, Outcome::Holds);

    let active = prepare(&source.replace("if x then true", "if x then false")).unwrap();
    assert_eq!(
        check(&active, "S", "Live", None).unwrap_err().kind,
        DiagnosticKind::Evaluation
    );
}
