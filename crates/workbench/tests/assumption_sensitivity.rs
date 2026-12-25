//! Exact-check controls for future assumption analysis.

use model_workbench::{
    CheckOptions, Outcome, TriggerCoverage, check, compare_fairness, encode_trace, prepare, replay,
};

#[path = "../examples/fairness_fixture/mod.rs"]
mod fairness_fixture;
use fairness_fixture::{FAIR_LOCK, PRINT_PROPERTY, print_shop};

#[test]
fn fair_lock_distinguishes_weak_and_strong_acquisition_fairness() {
    let document = prepare(FAIR_LOCK).unwrap();
    let expected = [("Weak", Outcome::Violation), ("Strong", Outcome::Holds)];
    for ordered in [expected, [expected[1], expected[0]]] {
        let names = ordered.map(|(name, _)| name);
        let compared = compare_fairness(
            &document,
            "NoStarvation",
            &names,
            None,
            &CheckOptions::default(),
        )
        .unwrap();
        assert!(compared.unstarted.is_empty());
        assert_eq!(compared.probes.len(), ordered.len());
        for (probe, (name, outcome)) in compared.probes.into_iter().zip(ordered) {
            assert_eq!(probe.scenario, name);
            let report = probe.check.result.unwrap();
            let ordinary = check(&document, name, "NoStarvation", None).unwrap();
            assert_eq!(report.outcome, outcome);
            assert_eq!(report.stats, ordinary.stats);
            assert_eq!((report.stats.states, report.stats.named_edges), (8, 14));
            let TriggerCoverage::Observed { scans, .. } = probe.check.trigger_coverage else {
                panic!("expected temporal trigger coverage");
            };
            assert_eq!(scans.exhaustive, outcome == Outcome::Holds);
            assert_eq!(
                scans.responses[0].pending,
                if outcome == Outcome::Holds { 2 } else { 1 }
            );
            if outcome == Outcome::Violation {
                let trace = encode_trace(&report).unwrap();
                assert_eq!(trace, encode_trace(&ordinary).unwrap());
                let replayed = replay(&document, &trace, None).unwrap();
                assert_eq!(replayed.selection, report.selection);
                assert_eq!(Some(replayed.witness), report.witness);
                assert_eq!(replayed.lasso, report.lasso);
            }
        }
    }
}

#[test]
fn print_shop_fairness_settings_match_exact_checks_and_replay() {
    let (source, settings) = print_shop();
    let document = prepare(&source).unwrap();
    let names: Vec<_> = settings
        .iter()
        .map(|(scenario, _)| scenario.as_str())
        .collect();
    let comparison = compare_fairness(
        &document,
        PRINT_PROPERTY,
        &names,
        None,
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(comparison.probes.len(), settings.len());
    assert!(comparison.unstarted.is_empty());
    let mut work = 0;
    for ((scenario, sufficient), probe) in settings.into_iter().zip(comparison.probes) {
        let report = check(&document, &scenario, PRINT_PROPERTY, None).unwrap();
        assert_eq!(probe.scenario, scenario);
        let compared = probe.check.result.unwrap();
        assert_eq!(compared.outcome, report.outcome, "{scenario}");
        assert_eq!(compared.stats, report.stats, "{scenario}");
        assert_eq!(probe.check.work, report.stats.work, "{scenario}");
        work += probe.check.work;
        assert_eq!(
            report.outcome,
            if sufficient {
                Outcome::Holds
            } else {
                Outcome::Violation
            },
            "{scenario}"
        );
        assert_eq!(
            (report.stats.states, report.stats.named_edges),
            (72, 148),
            "{scenario}"
        );
        if !sufficient {
            let trace = encode_trace(&compared).unwrap();
            assert_eq!(trace, encode_trace(&report).unwrap(), "{scenario}");
            let replayed = replay(&document, &trace, None).unwrap();
            assert_eq!(replayed.selection, report.selection, "{scenario}");
            assert_eq!(Some(replayed.instance), report.instance, "{scenario}");
            assert_eq!(Some(replayed.witness), report.witness, "{scenario}");
            assert_eq!(replayed.lasso, report.lasso, "{scenario}");
        }
    }
    assert_eq!(comparison.work, work);
}

const DELIVERY_PROJECTIONS: &str = r"
model DeliveryProjections {
  enum Status { Pending, Done, Lost }
  const allowBypass: Bool
  const allowLoss: Bool
  var status: Status

  init { status == Pending }

  action deliver() when allowBypass and status == Pending {
    status := Done
  }
  action lose() when allowLoss and status == Pending {
    status := Lost
  }

  temporal Delivered = always((status == Pending) implies eventually(status == Done))

  scenario Fifo {
    bind allowBypass = false
    bind allowLoss = false
    assume weak_fair(deliver())
  }
  scenario Bypass extends Fifo {
    bind allowBypass = true
  }
  scenario BypassAndLoss extends Bypass {
    bind allowLoss = true
  }

  check Delivered in Fifo
  check Delivered in Bypass
  check Delivered in BypassAndLoss
}
";

#[test]
fn adding_edges_can_change_fair_liveness_from_fail_to_pass_to_fail() {
    let document = prepare(DELIVERY_PROJECTIONS).unwrap();
    for (scenario, outcome, counts) in [
        ("Fifo", Outcome::Violation, (1, 0)),
        ("Bypass", Outcome::Holds, (2, 1)),
        ("BypassAndLoss", Outcome::Violation, (3, 2)),
    ] {
        let report = check(&document, scenario, "Delivered", None).unwrap();
        assert_eq!(report.outcome, outcome);
        assert_eq!((report.stats.states, report.stats.named_edges), counts);
        if outcome == Outcome::Violation {
            let trace = encode_trace(&report).unwrap();
            let replayed = replay(&document, &trace, None).unwrap();
            assert_eq!(replayed.selection, report.selection, "{scenario}");
            assert_eq!(Some(replayed.instance), report.instance, "{scenario}");
            assert_eq!(Some(replayed.witness), report.witness);
            assert_eq!(replayed.lasso, report.lasso);
        }
    }
}
