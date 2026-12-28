use std::collections::BTreeMap;

use model_workbench::{
    Binding, CheckOptions, DiagnosticKind, Instance, Outcome, TriggerCoverage, Value, check,
    check_instance, check_with_trigger_coverage, encode_trace, prepare, replay,
};
use proptest::prelude::*;

#[test]
fn free_world_checks_both_environment_values_and_replays_the_failing_assignment() {
    let source = include_str!("fixtures/free_world.model");
    let document = prepare(source).unwrap();
    let checked = check(&document, "WithRule", "Arrives", None).unwrap();
    assert_eq!(checked.outcome, Outcome::Holds);
    assert_eq!(checked.stats.admissible_instances, 2);
    let work = checked.stats.work;
    for (limit, expected) in [
        (work - 1, Outcome::Cutoff),
        (work, Outcome::Holds),
        (work + 1, Outcome::Holds),
    ] {
        let observed = check_with_trigger_coverage(
            &document,
            "WithRule",
            "Arrives",
            None,
            &CheckOptions {
                work_limit: Some(limit),
                ..Default::default()
            },
        );
        assert_eq!(observed.result.unwrap().outcome, expected);
        let TriggerCoverage::Observed { scans, .. } = observed.trigger_coverage else {
            panic!("expected temporal coverage");
        };
        assert_eq!(scans.exhaustive, expected == Outcome::Holds);
    }

    let failure = check(&document, "WithoutRule", "Arrives", None).unwrap();
    assert_eq!(failure.outcome, Outcome::Violation);
    let bytes = encode_trace(&failure).unwrap();
    let replayed = replay(&document, &bytes, None).unwrap();
    let mut instance = failure.instance.unwrap();
    assert_eq!(replayed.instance, instance);
    assert_eq!(replayed.lasso, failure.lasso);
    assert_eq!(Some(replayed.witness), failure.witness);
    let greeting = instance
        .bindings
        .iter_mut()
        .find(|binding| binding.name == "greets")
        .unwrap();
    assert_eq!(greeting.value, Value::Bool(false));
    greeting.value = Value::Bool(true);
    assert_eq!(
        check_instance(&document, "WithoutRule", "Arrives", &instance, None)
            .unwrap()
            .outcome,
        Outcome::Holds
    );
    assert_eq!(
        replay(&prepare(&format!("{source}\n")).unwrap(), &bytes, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn configuration_search_agrees_with_pins_and_grounds_fairness_per_assignment(
        false_initial in any::<bool>(),
        true_initial in any::<bool>(),
        false_finishes in any::<bool>(),
        true_finishes in any::<bool>(),
        allow_false in any::<bool>(),
        allow_true in any::<bool>(),
    ) {
        let source = format!(r"
model Grounded {{
    const picked: Bool
    fact Allowed = if picked then {allow_true} else {allow_false}
    var done: Bool
    init {{ not done and (if picked then {true_initial} else {false_initial}) }}
    action finish(setting: Bool) when not done and (if setting then {true_finishes} else {false_finishes}) {{
        done := true
    }}
    temporal Progress = always(true implies eventually(done))
    scenario S {{ assume weak_fair(finish(picked)) }}
    check Progress in S
}}");
        let document = prepare(&source).unwrap();
        let mut all = Vec::new();
        for (picked, allowed, initial, finishes) in [
            (false, allow_false, false_initial, false_finishes),
            (true, allow_true, true_initial, true_finishes),
        ] {
            if !allowed {
                continue;
            }
            let pin = Instance {
                scope: BTreeMap::new(),
                bindings: vec![Binding { name: "picked".to_owned(), value: Value::Bool(picked) }],
            };
            let actual = check_instance(&document, "S", "Progress", &pin, None)
                .map(|report| report.outcome).map_err(|error| error.kind);
            let expected = if !initial { Err(DiagnosticKind::NoInitialState) } else if finishes { Ok(Outcome::Holds) } else { Ok(Outcome::Violation) };
            prop_assert_eq!(actual, expected);
            all.push(actual);
        }
        let expected = if all.contains(&Ok(Outcome::Violation)) {
            Ok(Outcome::Violation)
        } else if all.is_empty() {
            Err(DiagnosticKind::NoInstance)
        } else if all.contains(&Err(DiagnosticKind::NoInitialState)) {
            Err(DiagnosticKind::NoInitialState)
        } else {
            Ok(Outcome::Holds)
        };
        let actual = check(&document, "S", "Progress", None);
        if let Ok(report) = &actual
            && report.outcome == Outcome::Violation
        {
            let bytes = encode_trace(report).unwrap();
            let replayed = replay(&document, &bytes, None).unwrap();
            prop_assert_eq!(Some(replayed.instance), report.instance.clone());
        }
        prop_assert_eq!(actual.map(|report| report.outcome).map_err(|error| error.kind), expected);
    }
}

#[test]
fn a_mixed_initialization_cannot_justify_holds_but_can_still_be_refuted() {
    let document = prepare(
        r"
model EmptyConfiguration {
    const starts: Bool
    init { starts }
    temporal Immediate = always(true implies eventually(true))
    temporal Impossible = always(true implies eventually(false))
    scenario S {}
    check Immediate in S
    check Impossible in S
}",
    )
    .unwrap();
    let observed =
        check_with_trigger_coverage(&document, "S", "Immediate", None, &CheckOptions::default());
    assert_eq!(
        observed.result.unwrap_err().kind,
        DiagnosticKind::NoInitialState
    );
    let TriggerCoverage::Observed {
        admissible_instances,
        initialized_instances,
        scans,
    } = observed.trigger_coverage
    else {
        panic!("expected coverage of the initialized configuration");
    };
    assert_eq!((admissible_instances, initialized_instances), (2, 1));
    assert!(!scans.exhaustive);

    let failure = check(&document, "S", "Impossible", None).unwrap();
    assert_eq!(failure.outcome, Outcome::Violation);
    let trace = encode_trace(&failure).unwrap();
    let replayed = replay(&document, &trace, None).unwrap();
    assert_eq!(replayed.instance.bindings[0].value, Value::Bool(true));
    assert_eq!(
        check(&document, "S", "Impossible", Some(failure.stats.work - 1))
            .unwrap()
            .outcome,
        Outcome::Cutoff
    );
}
