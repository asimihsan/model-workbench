use model_workbench::{
    CheckOptions, Outcome, RuleInteraction, RuleSensitivityEvidence, RuleSensitivityOptions,
    TriggerCoverage, Value, check, check_rule_sensitivity, check_scenario_selection,
    compare_rule_sensitivity_with_activations, encode_trace, prepare, replay, replay_rule_setting,
};

const SOURCE: &str = include_str!("../../../examples/ordered-notices/ordered_notices.model");

#[test]
fn authored_and_synthesized_transition_guarantees_have_the_same_sensitivity() {
    let ad_hoc = SOURCE.replace("  check NeverShowOlder in TwoCarriers expect holds\n", "");
    assert_ne!(SOURCE, ad_hoc);
    for source in [SOURCE, &ad_hoc] {
        let document = prepare(source).unwrap();
        let report = check_rule_sensitivity(
            &document,
            "TwoCarriers",
            &["NeverShowOlder", "FinalNoticeIsLatest"],
            &["rejectStale", "secondCarrier"],
            RuleSensitivityOptions {
                pairs: true,
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(report.rows.len(), 4);
        for row in &report.rows {
            let is_unguarded = row.identity.removed.as_slice() == ["rejectStale"];
            let is_pair = row.identity.removed.len() == 2;
            let [settlement, order] = row.cells.as_slice() else {
                panic!("expected both guarantee results");
            };
            assert_eq!(&settlement.property, "FinalNoticeIsLatest");
            assert_eq!(&order.property, "NeverShowOlder");
            let observed = order.check.as_ref().unwrap();
            let order_result = observed.result.as_ref().unwrap();
            assert_eq!(observed.trigger_coverage, TriggerCoverage::NotApplicable);
            assert_eq!(
                settlement
                    .check
                    .as_ref()
                    .unwrap()
                    .result
                    .as_ref()
                    .unwrap()
                    .outcome,
                Outcome::Holds
            );
            assert_eq!(
                order_result.outcome,
                if is_unguarded {
                    Outcome::Violation
                } else {
                    Outcome::Holds
                }
            );
            assert_eq!(
                order.interaction,
                is_pair.then_some(RuleInteraction::MaskedViolation)
            );
            if is_unguarded {
                let RuleSensitivityEvidence::Verified { trace, .. } = &order.evidence else {
                    panic!("expected a verified transition witness");
                };
                let replayed = replay_rule_setting(&document, &row.identity, trace, None).unwrap();
                let [first, second] = replayed.witness.steps.as_slice() else {
                    panic!("expected two deliveries");
                };
                for (step, expected) in [(first, "Later"), (second, "Earlier")] {
                    assert_eq!(step.action, "deliver");
                    assert!(matches!(
                        step.arguments.as_slice(),
                        [argument] if matches!(&argument.value, Value::Atom(atom) if atom.name == expected)
                    ));
                }
                assert!(
                    replay_rule_setting(&document, &report.rows[0].identity, trace, None).is_err()
                );
            }
        }
    }
}

#[test]
fn scenario_comparison_preserves_transition_witness_and_exact_cutoff() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, expected) in [
        ("TwoCarriers", Outcome::Holds),
        ("Unguarded", Outcome::Violation),
    ] {
        let checked = check(&document, scenario, "NeverShowOlder", None).unwrap();
        assert_eq!(checked.outcome, expected);
        let work = checked.stats.work;
        for (allowance, outcome) in [
            (0, Outcome::Cutoff),
            (work - 1, Outcome::Cutoff),
            (work, expected),
            (work + 1, expected),
        ] {
            let result = check_scenario_selection(
                &document,
                scenario,
                "NeverShowOlder",
                &CheckOptions {
                    work_limit: Some(allowance),
                    ..Default::default()
                },
            );
            assert_eq!(result.inputs.unwrap().selection, checked.selection);
            let result = result.result.unwrap();
            assert_eq!(result.outcome, outcome, "{scenario} with {allowance} units");
            if result.outcome == Outcome::Violation {
                let trace = encode_trace(&result).unwrap();
                let replayed = replay(&document, &trace, None).unwrap();
                assert_eq!(Some(replayed.witness), checked.witness);
            }
        }
    }
}

#[test]
fn activation_still_requires_a_state_invariant() {
    let document = prepare(SOURCE).unwrap();
    let result = compare_rule_sensitivity_with_activations(
        &document,
        &["TwoCarriers"],
        &["FinalNoticeIsLatest"],
        &["NeverShowOlder"],
        &["rejectStale"],
        RuleSensitivityOptions::default(),
    );
    assert!(
        result
            .unwrap_err()
            .message
            .contains("requires a state invariant")
    );
}

#[test]
fn recovery_is_reachable_after_the_actual_regression() {
    let document = prepare(SOURCE).unwrap();
    let report = check(&document, "Unguarded", "SettledAfterReversal", None).unwrap();
    assert_eq!(report.outcome, Outcome::Found);
    let trace = encode_trace(&report).unwrap();
    let replayed = replay(&document, &trace, None).unwrap();
    let [first, second, last] = replayed.witness.steps.as_slice() else {
        panic!("expected two deliveries and settlement");
    };
    for (step, expected) in [(first, "Later"), (second, "Earlier")] {
        assert_eq!(step.action, "deliver");
        assert!(matches!(
            step.arguments.as_slice(),
            [argument] if matches!(&argument.value, Value::Atom(atom) if atom.name == expected)
        ));
    }
    assert_eq!(last.action, "settle");

    let disabled = SOURCE.replace(
        "action settle() when pending == {}",
        "action settle() when false",
    );
    assert_ne!(disabled, SOURCE);
    let document = prepare(&disabled).unwrap();
    for (property, outcome) in [
        ("FinalNoticeIsLatest", Outcome::Holds),
        ("SettledAfterReversal", Outcome::Unreachable),
    ] {
        assert_eq!(
            check(&document, "Unguarded", property, None)
                .unwrap()
                .outcome,
            outcome
        );
    }
}

#[test]
fn sensitivity_rejects_a_declared_reachability_query() {
    let document = prepare(SOURCE).unwrap();
    let error = check_rule_sensitivity(
        &document,
        "Unguarded",
        &["SettledAfterReversal"],
        &["secondCarrier"],
        RuleSensitivityOptions::default(),
    )
    .unwrap_err();
    assert!(
        error
            .message
            .contains("sensitivity requires a state invariant")
    );
}
