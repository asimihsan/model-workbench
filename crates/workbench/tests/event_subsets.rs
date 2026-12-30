use model_workbench::{
    DiagnosticKind, EventParameterSweep, EventSwitch, RuleSensitivityEvidence,
    RuleSensitivityOptions, compare_event_parameter, compare_event_subsets, prepare,
    recreate_rule_setting, replay_rule_setting,
};
use model_workbench_protocol::event_subsets::MatchedOutcome;

fn event(name: &str, enabled_when: bool) -> EventSwitch {
    EventSwitch {
        name: name.into(),
        enabled_when,
    }
}

const SOURCE: &str = r"
model Events {
    const allowA: Bool
    const preventB: Bool
    const flipped: Bool
    var a: Bool
    var b: Bool
    init { not a and not b }
    action first() when allowA and not a { a := true }
    action second() when not preventB and not b { b := true }
    invariant First = not (if flipped then b else a)
    invariant Probe = not a
    invariant Second = not (if flipped then a else b)
    scenario Left { bind allowA = false bind preventB = false bind flipped = false }
    scenario Right extends Left { bind flipped = true }
}";

#[test]
fn independent_minima_follow_each_property_and_environment_with_mixed_polarity() {
    let document = prepare(SOURCE).unwrap();
    let result = compare_event_subsets(
        &document,
        &["Right", "Left"],
        &["Second", "First"],
        &["Probe"],
        &[event("preventB", false), event("allowA", true)],
        RuleSensitivityOptions::default().into(),
    )
    .unwrap();
    assert_eq!(result.checked.rows.len(), 8);
    assert_eq!(result.summary.groups.len(), 4);
    assert_eq!(result.comparisons.len(), 2);
    for (comparison, (property, cell)) in
        result.comparisons.iter().zip([("First", 0), ("Second", 2)])
    {
        assert_eq!(
            (comparison.property.as_str(), comparison.cell),
            (property, cell)
        );
        assert_eq!(
            (comparison.first.as_str(), comparison.second.as_str()),
            ("Left", "Right")
        );
        assert_eq!(comparison.assignments.len(), 4);
        for assignment in &comparison.assignments {
            let left = &result.checked.rows[assignment.first_row];
            let right = &result.checked.rows[assignment.second_row];
            assert_eq!(left.identity.event_bindings, right.identity.event_bindings);
            let bindings = &left.identity.event_bindings;
            let a = bindings[0].value == model_workbench::Value::Bool(true);
            let b = bindings[1].value == model_workbench::Value::Bool(false);
            let (first_fails, second_fails) = if property == "First" { (a, b) } else { (b, a) };
            let expected = match (first_fails, second_fails) {
                (false, false) => MatchedOutcome::BothHold,
                (true, true) => MatchedOutcome::BothViolate,
                (true, false) => MatchedOutcome::FirstOnlyViolates,
                (false, true) => MatchedOutcome::SecondOnlyViolates,
            };
            assert_eq!(assignment.outcome, expected);
        }
    }
    for group in result.summary.groups {
        let a = (group.property == "First") == (group.scenario == "Left");
        let expected = if a { "allowA" } else { "preventB" };
        assert!(group.complete);
        let [failure] = group.minimal_failing.as_slice() else {
            panic!("expected one minimum")
        };
        assert_eq!(failure.enabled, [expected]);
        let row = &result.checked.rows[failure.evidence.row];
        assert_eq!(row.identity.scenario, group.scenario);
        assert_eq!(row.identity.version, 3);
        assert!(row.identity.removed.is_empty());
        let cell = &row.cells[failure.evidence.cell];
        assert_eq!(cell.property, group.property);
        let RuleSensitivityEvidence::Verified { trace, .. } = &cell.evidence else {
            panic!("missing replay")
        };
        let verified = replay_rule_setting(&document, &row.identity, trace, None).unwrap();
        assert_eq!(verified.selection.property, group.property);
        assert_eq!(verified.selection.scenario, row.identity.derived_scenario);
        assert_eq!(
            verified.selection.bindings,
            row.effective.as_ref().unwrap().bindings
        );
        let mut altered = row.identity.clone();
        altered.event_bindings.reverse();
        assert!(recreate_rule_setting(&document, &altered).is_err());
        altered = row.identity.clone();
        altered.event_bindings[0].value = model_workbench::Value::Bool(!a);
        assert!(recreate_rule_setting(&document, &altered).is_err());
    }
}

#[test]
fn invalid_events_and_indirect_fairness_dependencies_fail_even_at_zero_work() {
    let zero = RuleSensitivityOptions {
        total_work_limit: 0,
        ..Default::default()
    };
    let doc = prepare(SOURCE).unwrap();
    for events in [
        vec![event("allowA", false), event("allowA", true)],
        vec![event("missing", true)],
        vec![],
    ] {
        assert!(
            compare_event_subsets(&doc, &["Left"], &["First"], &[], &events, zero.into()).is_err()
        );
    }
    let source = r"
model Paths {
    const choose: Bool
    var ready: Bool
    init { not ready }
    fn selected(): Bool = not choose
    action deliver(flag: Bool) when not ready { ready := flag }
    temporal Progress = always((not ready) implies eventually(ready))
    scenario Parent { bind choose = false assume weak_fair(deliver(selected())) }
    scenario S extends Parent {}
    check Progress in S
}";
    for polarity in [false, true] {
        let doc = prepare(source).unwrap();
        let error = compare_event_subsets(
            &doc,
            &["S"],
            &["Progress"],
            &[],
            &[event("choose", polarity)],
            zero.into(),
        )
        .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Unsupported, "{error:?}");
    }
}

#[test]
fn enum_event_sweep_checks_grounded_fairness_before_funding_the_matrix() {
    let model = r"
model Paths {
    enum Lane { A, B }
    const route: Lane
    const allowed: Bool
    var ready: Bool
    init { not ready }
    action deliver(lane: Lane) when allowed and not ready and lane == route { ready := true }
    temporal Progress = always(not ready implies eventually(ready))
    scenario S { bind route = A bind allowed = true assume weak_fair(deliver(route)) }
    check Progress in S
}";
    let run = |source: &str| {
        compare_event_parameter(
            &prepare(source).unwrap(),
            &["S"],
            &["Progress"],
            &[],
            &[event("allowed", true)],
            EventParameterSweep {
                name: "route",
                values: &["B"],
            },
            RuleSensitivityOptions {
                total_work_limit: 0,
                ..Default::default()
            }
            .into(),
        )
    };
    assert_eq!(run(model).unwrap_err().kind, DiagnosticKind::Unsupported);
    let fixed_argument = model.replace("deliver(route)", "deliver(A)");
    let report = run(&fixed_argument).unwrap();
    assert_eq!(report.checked.rows.len(), 3);
    assert_eq!(report.parameter.unwrap().baseline_rows, [0]);
    assert!(
        report
            .checked
            .rows
            .iter()
            .all(|row| row.cells[0].check.is_none())
    );
}

#[test]
fn failed_replay_cannot_establish_a_minimum_even_for_the_empty_set() {
    let doc = prepare(&SOURCE.replace(
        "invariant First = not (if flipped then b else a)",
        "invariant First = false",
    ))
    .unwrap();
    let run = |limit| {
        compare_event_subsets(
            &doc,
            &["Left"],
            &["First"],
            &[],
            &[event("allowA", true)],
            RuleSensitivityOptions {
                total_work_limit: limit,
                ..Default::default()
            }
            .into(),
        )
        .unwrap()
    };
    let full = run(500000);
    let first = &full.checked.rows[0].cells[0];
    let RuleSensitivityEvidence::Verified { work, .. } = &first.evidence else {
        panic!("missing replay")
    };
    let end = first.check.as_ref().unwrap().work + *work;
    let incomplete = run(end - 1);
    assert!(matches!(
        incomplete.checked.rows[0].cells[0].evidence,
        RuleSensitivityEvidence::Incomplete { .. }
    ));
    assert!(incomplete.summary.groups[0].minimal_failing.is_empty());
    let exact = run(end);
    assert!(!exact.summary.groups[0].complete);
    assert_eq!(exact.summary.groups[0].minimal_failing.len(), 1);
    assert!(
        exact.summary.groups[0].minimal_failing[0]
            .enabled
            .is_empty()
    );
}
