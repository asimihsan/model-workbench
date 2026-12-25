use model_workbench::{
    Binding, CheckOptions, CheckReport, DiagnosticKind, Document, ExecutionMode,
    FAIRNESS_PROBE_LIMIT, FairnessComparison, FairnessSetting, GraphReuseStats, Instance, Outcome,
    StorageMode, Value, check_instance_with_options, check_with_options, compare_fairness,
    compare_fairness_minimality, compare_fairness_minimality_reusing_graph,
    compare_fairness_reusing_graph, encode_trace, prepare, replay,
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

fn assert_exact(document: &Document, expected: &FairnessComparison, actual: &FairnessComparison) {
    assert_eq!(expected.work, actual.work);
    assert_eq!(expected.unstarted, actual.unstarted);
    assert_eq!(expected.probes.len(), actual.probes.len());
    for (expected, actual) in expected.probes.iter().zip(&actual.probes) {
        assert_eq!(expected.scenario, actual.scenario);
        assert_eq!(expected.check.work, actual.check.work);
        assert_eq!(
            expected.check.trigger_coverage,
            actual.check.trigger_coverage
        );
        match (&expected.check.result, &actual.check.result) {
            (Ok(a), Ok(b)) => {
                assert_eq!(a.selection, b.selection);
                assert_eq!(a.execution, b.execution);
                assert_eq!(a.engine, b.engine);
                assert_eq!(a.coverage, b.coverage);
                assert_eq!(a.expectation, b.expectation);
                assert_eq!(a.outcome, b.outcome);
                assert_eq!(a.stats, b.stats);
                assert_eq!(a.instance, b.instance);
                assert_eq!(a.witness, b.witness);
                assert_eq!(a.lasso, b.lasso);
                if a.outcome == Outcome::Violation {
                    let trace = encode_trace(b).unwrap();
                    assert_eq!(trace, encode_trace(a).unwrap());
                    let replayed = replay(document, &trace, None).unwrap();
                    assert_eq!(replayed.selection, b.selection);
                    assert_eq!(Some(replayed.instance), b.instance);
                    assert_eq!(Some(replayed.witness), b.witness);
                    assert_eq!(replayed.lasso, b.lasso);
                }
            }
            (Err(a), Err(b)) => {
                assert_eq!(a.kind, b.kind);
                assert_eq!(a.message, b.message);
                assert_eq!(a.span, b.span);
            }
            pair => panic!("results differ: {pair:?}"),
        }
    }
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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn reused_graph_matches_exact_named_checks(
        tail in prop::collection::vec(0usize..SCENARIOS.len(), 1..6),
        pinned in any::<bool>(),
        storage in any::<bool>(),
        enumerate in any::<bool>(),
        cutoff in any::<u16>(),
    ) {
        let document = prepare(MODEL).unwrap();
        let names: Vec<_> = ["Base"].into_iter().chain(tail.iter().map(|&i| SCENARIOS[i])).collect();
        let pin = pinned.then(|| pin(true));
        let mut options = CheckOptions {
            storage: if storage { StorageMode::Auto } else { StorageMode::Generic },
            execution: if enumerate { ExecutionMode::Enumerate } else { ExecutionMode::Auto },
            ..Default::default()
        };
        let full = compare_fairness(&document, "Progress", &names, pin.as_ref(), &options).unwrap();
        for limit in [0, full.probes[0].check.work, full.work, full.work - 1, u64::from(cutoff) % (full.work + 1)] {
            options.work_limit = Some(limit);
            let expected = compare_fairness(&document, "Progress", &names, pin.as_ref(), &options).unwrap();
            let (actual, reuse) = compare_fairness_reusing_graph(&document, "Progress", &names, pin.as_ref(), &options).unwrap();
            assert_exact(&document, &expected, &actual);
            if limit == full.work {
                prop_assert_eq!(reuse, GraphReuseStats { builds: 1, hits: names.len() - 1 });
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn graph_reuse_preserves_listed_minimality_under_each_budget(
        priorities in prop::array::uniform4(any::<u8>()),
        pinned in any::<bool>(),
    ) {
        let document = prepare(MODEL).unwrap();
        let instance = pinned.then(|| pin(true));
        let mut order = [0, 1, 2, 3];
        order.sort_unstable_by_key(|&index| (priorities[index], index));
        let points = [[0, 0], [1, 0], [0, 1], [1, 1]];
        let settings = order.map(|index| FairnessSetting {
            scenario: SCENARIOS[index],
            coordinates: &points[index],
        });
        let full = compare_fairness_minimality(
            &document, "Progress", &settings, instance.as_ref(), &CheckOptions::default(),
        ).unwrap();
        let first = full.comparison.probes[0].check.work;
        let complete = full.comparison.work;
        for limit in [0, first, first + 1, complete - 1, complete] {
            let options = CheckOptions { work_limit: Some(limit), ..Default::default() };
            let fresh = compare_fairness_minimality(
                &document, "Progress", &settings, instance.as_ref(), &options,
            ).unwrap();
            let (reused, reuse) = compare_fairness_minimality_reusing_graph(
                &document, "Progress", &settings, instance.as_ref(), &options,
            ).unwrap();
            assert_exact(&document, &fresh.comparison, &reused.comparison);
            prop_assert_eq!(fresh.minimality, reused.minimality);
            prop_assert_eq!(fresh.coordinates, reused.coordinates);
            if limit == complete {
                prop_assert_eq!(reuse, GraphReuseStats { builds: 1, hits: 3 });
            }
        }
    }
}

#[test]
fn cutoff_after_a_complete_probe_falls_back_to_the_partial_graph() {
    let document = prepare(MODEL).unwrap();
    let names = ["Base", "Weak", "Strong"];
    let settings = [
        FairnessSetting {
            scenario: "Base",
            coordinates: &[0],
        },
        FairnessSetting {
            scenario: "Weak",
            coordinates: &[1],
        },
        FairnessSetting {
            scenario: "Strong",
            coordinates: &[2],
        },
    ];
    let full = compare_fairness(
        &document,
        "Progress",
        &names,
        None,
        &CheckOptions::default(),
    )
    .unwrap();
    let start = full.probes[0].check.work;
    let mut prefix = None;
    let mut saw_payable = false;
    for limit in start + 1..=start + full.probes[1].check.work {
        let options = CheckOptions {
            work_limit: Some(limit),
            ..Default::default()
        };
        let expected = compare_fairness(&document, "Progress", &names, None, &options).unwrap();
        let (actual, reuse) = compare_fairness_minimality_reusing_graph(
            &document, "Progress", &settings, None, &options,
        )
        .unwrap();
        assert_exact(&document, &expected, &actual.comparison);
        let actual = actual.comparison;
        if reuse.builds == 2 {
            let report = actual.probes[1].check.result.as_ref().unwrap();
            assert_eq!(report.outcome, Outcome::Cutoff);
            assert_eq!(actual.unstarted, ["Strong"]);
            if report.stats.states > 0 {
                prefix = Some(limit);
            }
        }
        if reuse.hits == 1 {
            assert_eq!(prefix, Some(limit - 1));
            saw_payable = true;
            break;
        }
    }
    assert!(saw_payable);
}

#[test]
fn a_changed_fixed_mask_starts_a_new_session_for_the_same_pin() {
    let document = prepare(MODEL).unwrap();
    let names = ["Base", "Weak", "Free", "Free", "Strong"];
    let pinned = pin(true);
    let options = CheckOptions::default();
    let expected =
        compare_fairness(&document, "Progress", &names, Some(&pinned), &options).unwrap();
    let (actual, reuse) =
        compare_fairness_reusing_graph(&document, "Progress", &names, Some(&pinned), &options)
            .unwrap();
    assert_exact(&document, &expected, &actual);
    assert_eq!(reuse, GraphReuseStats { builds: 3, hits: 2 });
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
