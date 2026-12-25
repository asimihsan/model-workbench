//! Exact-check controls for future assumption analysis.

use std::fmt::Write as _;

use model_workbench::{
    CheckOptions, Outcome, check, compare_fairness, encode_trace, prepare, replay,
};

const PRINT_SHOP: &str = include_str!("../../../examples/print-shop/print_shop.model");
const PROPERTY: &str = "AllOrdersPrinted";

const WARMUP: u8 = 1;
const POSTER: u8 = 2;
const MAP: u8 = 4;
const INSPECT: u8 = 8;

fn append_scenario(source: &mut String, name: &str, mask: u8, grouped: bool) {
    writeln!(
        source,
        "scenario {name} extends BellsOnly {{
           bind readInOrder = true
           bind inspectLedger = true"
    )
    .unwrap();
    if mask & WARMUP != 0 {
        source.push_str("assume weak_fair(finishWarmup())\n");
    }
    if grouped {
        if mask & (POSTER | MAP) != 0 {
            assert_eq!(mask & (POSTER | MAP), POSTER | MAP);
            source.push_str("assume all j in Job: weak_fair(hearBell(j))\n");
        }
    } else {
        for (bit, job) in [(POSTER, "Poster"), (MAP, "Map")] {
            if mask & bit != 0 {
                writeln!(source, "assume weak_fair(hearBell({job}))").unwrap();
            }
        }
    }
    if mask & INSPECT != 0 {
        source.push_str("assume weak_fair(inspect())\n");
    }
    source.push_str("}\n");
    writeln!(source, "check {PROPERTY} in {name}").unwrap();
}

#[test]
fn print_shop_fairness_settings_match_exact_checks_and_replay() {
    let (body, tail) = PRINT_SHOP.rsplit_once('}').unwrap();
    assert!(tail.trim().is_empty());
    let mut source = body.to_owned();
    let mut settings = Vec::new();
    for mask in 0..16 {
        let ground = format!("SensitivityGround{mask}");
        append_scenario(&mut source, &ground, mask, false);
        settings.push((ground, mask));
        if mask & (POSTER | MAP) == 0 || mask & (POSTER | MAP) == POSTER | MAP {
            let clause = format!("SensitivityClause{mask}");
            append_scenario(&mut source, &clause, mask, true);
            settings.push((clause, mask));
        }
    }
    assert_eq!(settings.len(), 24);
    source.push('}');
    let document = prepare(&source).unwrap();
    let names: Vec<_> = settings
        .iter()
        .map(|(scenario, _)| scenario.as_str())
        .collect();
    let comparison =
        compare_fairness(&document, PROPERTY, &names, None, &CheckOptions::default()).unwrap();
    assert_eq!(comparison.probes.len(), settings.len());
    assert!(comparison.unstarted.is_empty());
    let mut work = 0;
    for ((scenario, mask), probe) in settings.into_iter().zip(comparison.probes) {
        let report = check(&document, &scenario, PROPERTY, None).unwrap();
        assert_eq!(probe.scenario, scenario);
        let compared = probe.check.result.unwrap();
        assert_eq!(compared.outcome, report.outcome, "{scenario}");
        assert_eq!(compared.stats, report.stats, "{scenario}");
        assert_eq!(probe.check.work, report.stats.work, "{scenario}");
        work += probe.check.work;
        let sufficient = mask & (WARMUP | INSPECT) == WARMUP | INSPECT;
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
