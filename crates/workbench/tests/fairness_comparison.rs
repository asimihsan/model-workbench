use model_workbench::{
    Binding, CheckOptions, CheckReport, DiagnosticKind, Document, FAIRNESS_PROBE_LIMIT, Instance,
    Outcome, Value, check_instance_with_options, check_with_options, compare_fairness,
    encode_trace, prepare, replay,
};
use proptest::prelude::*;

const MODEL: &str = r"
model Delivery {
  sig Item
  const enabled: Bool
  var done: Bool

  init { not done }
  action deliver() when enabled and not done { done := true }

  temporal Progress = always((not done) implies eventually(done))
  invariant Waiting = not done

  scenario Free { scope Item = {a, b} }
  scenario Base extends Free { bind enabled = true }
  scenario Weak extends Base { assume weak_fair(deliver()) }
  scenario Strong extends Base { assume strong_fair(deliver()) }
  scenario Duplicate extends Weak { assume weak_fair(deliver()) }
  scenario Different extends Base { bind enabled = false }
  scenario Reordered extends Base { scope Item = {b, a} }

  check Progress in Free
  check Progress in Base expect holds
  check Progress in Weak
  check Progress in Strong
  check Progress in Duplicate
  check Progress in Different
  check Progress in Reordered
  check Waiting in Base
}
";

const SCENARIOS: [&str; 4] = ["Base", "Weak", "Strong", "Duplicate"];

fn pin(enabled: bool) -> Instance {
    Instance {
        scope: [("Item".into(), vec!["a".into(), "b".into()])].into(),
        bindings: vec![Binding {
            name: "enabled".into(),
            value: Value::Bool(enabled),
        }],
    }
}

fn check_exact(
    document: &Document,
    scenario: &str,
    instance: Option<&Instance>,
    work_limit: Option<u64>,
) -> CheckReport {
    let options = CheckOptions {
        work_limit,
        ..Default::default()
    };
    match instance {
        Some(instance) => {
            check_instance_with_options(document, scenario, "Progress", instance, &options)
        }
        None => check_with_options(document, scenario, "Progress", &options),
    }
    .unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn comparison_obeys_one_budget_and_preserves_exact_reports(
        order in prop::collection::vec(0usize..SCENARIOS.len(), 1..7),
        pinned in any::<bool>(),
        cutoff in any::<u16>(),
    ) {
        let document = prepare(MODEL).unwrap();
        let names: Vec<_> = order.iter().map(|&index| SCENARIOS[index]).collect();
        let pin = pinned.then(|| pin(true));
        let full: Vec<_> = names.iter().map(|name| check_exact(&document, name, pin.as_ref(), None)).collect();
        for (name, report) in names.iter().zip(&full) {
            let expected = if *name == "Base" { Outcome::Violation } else { Outcome::Holds };
            prop_assert_eq!(report.outcome, expected);
        }
        let total: u64 = full.iter().map(|report| report.stats.work).sum();

        for limit in [
            0,
            full[0].stats.work,
            total,
            total - 1,
            u64::from(cutoff) % (total + 1),
        ] {
            let options = CheckOptions { work_limit: Some(limit), ..Default::default() };
            let comparison = compare_fairness(&document, "Progress", &names, pin.as_ref(), &options).unwrap();
            prop_assert_eq!(comparison.work, limit.min(total));

            let mut start = 0;
            let mut expected_probes = 0;
            for (scenario, ordinary) in names.iter().zip(&full) {
                if start >= limit {
                    break;
                }
                let cap = limit - start;
                let probe = &comparison.probes[expected_probes];
                expected_probes += 1;
                let partial = (cap < ordinary.stats.work)
                    .then(|| check_exact(&document, scenario, pin.as_ref(), Some(cap)));
                let expected = partial.as_ref().unwrap_or(ordinary);
                let actual = probe.check.result.as_ref().unwrap();

                prop_assert_eq!(probe.scenario.as_str(), *scenario);
                prop_assert_eq!(&actual.selection, &expected.selection);
                prop_assert_eq!(actual.expectation, expected.expectation);
                prop_assert_eq!(actual.stats, expected.stats);
                prop_assert_eq!(probe.check.work, expected.stats.work);
                prop_assert_eq!(actual.outcome, expected.outcome);
                prop_assert_eq!(&actual.witness, &expected.witness);
                prop_assert_eq!(&actual.lasso, &expected.lasso);
                if actual.outcome == Outcome::Violation {
                    prop_assert_eq!(encode_trace(actual).unwrap(), encode_trace(expected).unwrap());
                }
                start += ordinary.stats.work;
            }
            prop_assert_eq!(comparison.probes.len(), expected_probes);
            let unstarted: Vec<_> = comparison.unstarted.iter().map(String::as_str).collect();
            prop_assert_eq!(unstarted.as_slice(), &names[expected_probes..]);
        }
    }
}

#[test]
fn late_mismatches_are_rejected_even_at_zero_work() {
    let document = prepare(MODEL).unwrap();
    let options = CheckOptions {
        work_limit: Some(0),
        ..Default::default()
    };
    for (scenario, instance, kind) in [
        ("Different", None, DiagnosticKind::Input),
        ("Different", Some(pin(true)), DiagnosticKind::Input),
        ("Reordered", None, DiagnosticKind::Input),
        ("Reordered", Some(pin(true)), DiagnosticKind::Input),
        ("Missing", None, DiagnosticKind::Input),
        ("Free", None, DiagnosticKind::Unsupported),
    ] {
        let error = compare_fairness(
            &document,
            "Progress",
            &["Base", scenario],
            instance.as_ref(),
            &options,
        )
        .unwrap_err();
        assert_eq!(error.kind, kind, "{scenario}");
    }

    for names in [vec![], vec!["Base"; FAIRNESS_PROBE_LIMIT + 1]] {
        let error = compare_fairness(&document, "Progress", &names, None, &options).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input);
    }
    let error = compare_fairness(&document, "Waiting", &["Base"], None, &options).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Unsupported);
}

#[test]
fn one_pin_accepts_different_fixed_subsets_and_keeps_replay_identity() {
    let document = prepare(MODEL).unwrap();
    let instance = pin(true);
    let comparison = compare_fairness(
        &document,
        "Progress",
        &["Free", "Weak"],
        Some(&instance),
        &CheckOptions::default(),
    )
    .unwrap();
    assert!(comparison.unstarted.is_empty());
    let violated = comparison.probes[0].check.result.as_ref().unwrap();
    assert_eq!(violated.outcome, Outcome::Violation);
    let held = comparison.probes[1].check.result.as_ref().unwrap();
    assert_eq!(held.outcome, Outcome::Holds);
    let trace = encode_trace(violated).unwrap();
    let replayed = replay(&document, &trace, None).unwrap();
    assert_eq!(replayed.selection.scenario, "Free");
    assert_eq!(replayed.instance, instance);
    assert_eq!(replayed.lasso, violated.lasso);
}

#[test]
fn diagnostics_charge_work_and_leave_the_rest_unstarted() {
    let source = MODEL.replace("init { not done }", "init { false }");
    let document = prepare(&source).unwrap();
    let comparison = compare_fairness(
        &document,
        "Progress",
        &["Base", "Weak"],
        None,
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(comparison.probes.len(), 1);
    assert_eq!(comparison.unstarted, ["Weak"]);
    let probe = &comparison.probes[0].check;
    assert_eq!(
        probe.result.as_ref().unwrap_err().kind,
        DiagnosticKind::NoInitialState
    );
    assert!(probe.work > 0);
    assert_eq!(comparison.work, probe.work);
}

#[test]
fn a_shared_pin_still_has_to_satisfy_the_model_facts() {
    let source = MODEL.replace("var done: Bool", "var done: Bool fact CanDeliver = enabled");
    let document = prepare(&source).unwrap();
    let comparison = compare_fairness(
        &document,
        "Progress",
        &["Free", "Free"],
        Some(&pin(false)),
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(comparison.probes.len(), 1);
    assert_eq!(comparison.unstarted, ["Free"]);
    let probe = &comparison.probes[0].check;
    assert_eq!(
        probe.result.as_ref().unwrap_err().kind,
        DiagnosticKind::NoInstance
    );
    assert!(probe.work > 0);
    assert_eq!(comparison.work, probe.work);
}
