use proptest::prelude::*;

use super::*;
use crate::{TriggerCoverage, encode_trace, prepare, replay};

// The strict ancestors of each point in the two-by-three lattice, computed
// independently of the generic coordinate comparator.
const POINTS: [[u8; 2]; 6] = [[0, 0], [1, 0], [0, 1], [1, 1], [0, 2], [1, 2]];
const LOWER: [u8; 6] = [0, 0b000001, 0b000001, 0b000111, 0b000101, 0b011111];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn certificates_agree_with_all_completions_of_a_bounded_truth_table(
        table in prop::collection::vec((0u8..4, any::<u8>()), POINTS.len()),
    ) {
        // 0 means omitted from the universe, 1 means holds, 2 means
        // violates, and 3 means unresolved. The second field permutes order.
        let mut order: Vec<_> = (0..POINTS.len()).filter(|&i| table[i].0 != 0).collect();
        order.sort_unstable_by_key(|&i| (table[i].1, i));
        let settings: Vec<_> = order.iter().map(|&i| FairnessSetting {
            scenario: ["A", "B", "C", "D", "E", "F"][i],
            coordinates: &POINTS[i],
        }).collect();
        let evidence: Vec<_> = order.iter().map(|&i| match table[i].0 {
            1 => Evidence::Holds,
            2 => Evidence::Violates,
            _ => Evidence::Unresolved,
        }).collect();
        let status = classify(&settings, &evidence);

        let mut passing = 0u8;
        let mut unknown = 0u8;
        for (i, &(result, _)) in table.iter().enumerate() {
            if result == 1 {
                passing |= 1 << i;
            }
            if result == 3 {
                unknown |= 1 << i;
            }
        }
        let mut minimal_in_every_completion = u8::MAX;
        let mut minimal_in_some_completion = 0u8;
        for completion in 0..(1 << POINTS.len()) {
            let passing = passing | (completion & unknown);
            let mut minimal = 0u8;
            for (i, &lower) in LOWER.iter().enumerate() {
                if passing & (1 << i) != 0 && passing & lower == 0 {
                    minimal |= 1 << i;
                }
            }
            minimal_in_every_completion &= minimal;
            minimal_in_some_completion |= minimal;
        }

        for (&i, result) in order.iter().zip(status) {
            let bit = 1 << i;
            match table[i].0 {
                2 => prop_assert_eq!(result, FairnessMinimality::Violates),
                3 => prop_assert_eq!(result, FairnessMinimality::Unresolved),
                _ if minimal_in_every_completion & bit != 0 => {
                    prop_assert_eq!(result, FairnessMinimality::Minimal);
                }
                _ if minimal_in_some_completion & bit == 0 => {
                    let FairnessMinimality::Dominated { predecessor } = result else {
                        prop_assert!(false, "expected exact domination of lattice point {i}");
                        return Ok(());
                    };
                    let first = order.iter().position(|&j| LOWER[i] & (1 << j) != 0 && table[j].0 == 1);
                    prop_assert_eq!(Some(predecessor), first);
                }
                _ => {
                    let FairnessMinimality::UnresolvedPredecessor { predecessor } = result else {
                        prop_assert!(false, "expected unresolved minimality of lattice point {i}");
                        return Ok(());
                    };
                    let first = order.iter().position(|&j| LOWER[i] & (1 << j) != 0 && table[j].0 == 3);
                    prop_assert_eq!(Some(predecessor), first);
                }
            }
        }
    }
}

const MODEL: &str = r"
model Delivery {
  var done: Bool
  init { not done }
  action primary() when not done { done := true }
  action alternate() when not done { done := true }

  temporal Progress = always((not done) implies eventually(done))
  temporal Quiet = always(false implies eventually(done))

  scenario Base {}
  scenario Primary extends Base { assume weak_fair(primary()) }
  scenario Alternate extends Base { assume weak_fair(alternate()) }
  scenario Both extends Primary { assume weak_fair(alternate()) }

  check Progress in Base
  check Progress in Primary
  check Progress in Alternate
  check Progress in Both
  check Quiet in Base
}
";

const SETTINGS: [FairnessSetting<'static>; 4] = [
    FairnessSetting {
        scenario: "Base",
        coordinates: &[0, 0],
    },
    FairnessSetting {
        scenario: "Primary",
        coordinates: &[1, 0],
    },
    FairnessSetting {
        scenario: "Alternate",
        coordinates: &[0, 1],
    },
    FairnessSetting {
        scenario: "Both",
        coordinates: &[1, 1],
    },
];

#[test]
fn exact_checks_report_incomparable_minima_and_retain_replay_identity() {
    let document = prepare(MODEL).unwrap();
    let report = compare_fairness_minimality(
        &document,
        "Progress",
        &SETTINGS,
        None,
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(
        report.minimality,
        [
            FairnessMinimality::Violates,
            FairnessMinimality::Minimal,
            FairnessMinimality::Minimal,
            FairnessMinimality::Dominated { predecessor: 1 },
        ],
    );
    assert!(report.comparison.unstarted.is_empty());
    let failed = report.comparison.probes[0].check.result.as_ref().unwrap();
    let trace = encode_trace(failed).unwrap();
    let replayed = replay(&document, &trace, None).unwrap();
    assert_eq!(replayed.selection.scenario, "Base");
    assert_eq!(replayed.lasso, failed.lasso);
}

#[test]
fn cutoff_below_a_passing_setting_prevents_its_certificate() {
    let document = prepare(MODEL).unwrap();
    let settings = [SETTINGS[1], SETTINGS[0], SETTINGS[2], SETTINGS[3]];
    let full = compare_fairness_minimality(
        &document,
        "Progress",
        &settings,
        None,
        &CheckOptions::default(),
    )
    .unwrap();
    let limit = full.comparison.probes[0].check.work + 1;
    let limited = compare_fairness_minimality(
        &document,
        "Progress",
        &settings,
        None,
        &CheckOptions {
            work_limit: Some(limit),
            ..CheckOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        limited.minimality,
        [
            FairnessMinimality::UnresolvedPredecessor { predecessor: 1 },
            FairnessMinimality::Unresolved,
            FairnessMinimality::Unresolved,
            FairnessMinimality::Unresolved,
        ],
    );
    assert_eq!(limited.comparison.probes.len(), 2);
    assert_eq!(
        limited.comparison.probes[1]
            .check
            .result
            .as_ref()
            .unwrap()
            .outcome,
        Outcome::Cutoff,
    );
    assert_eq!(limited.comparison.unstarted, ["Alternate", "Both"]);
    assert_eq!(limited.coordinates, [[1, 0], [0, 0], [0, 1], [1, 1]]);
    assert_eq!(limited.comparison.work, limit);
}

#[test]
fn a_diagnostic_is_not_an_exact_violation() {
    let source = MODEL.replace("init { not done }", "init { false }");
    let document = prepare(&source).unwrap();
    let report = compare_fairness_minimality(
        &document,
        "Progress",
        &SETTINGS,
        None,
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(report.minimality, [FairnessMinimality::Unresolved; 4]);
    assert_eq!(report.comparison.probes.len(), 1);
    let failed = report.comparison.probes[0]
        .check
        .result
        .as_ref()
        .unwrap_err();
    assert_eq!(failed.kind, DiagnosticKind::NoInitialState);
    assert_eq!(
        report.comparison.unstarted,
        ["Primary", "Alternate", "Both"]
    );
}

#[test]
fn singleton_universes_retain_trigger_absence_and_allow_no_passing_settings() {
    let document = prepare(MODEL).unwrap();
    let settings = [FairnessSetting {
        scenario: "Base",
        coordinates: &[],
    }];
    let quiet = compare_fairness_minimality(
        &document,
        "Quiet",
        &settings,
        None,
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(quiet.minimality, [FairnessMinimality::Minimal]);
    let TriggerCoverage::Observed { scans, .. } =
        &quiet.comparison.probes[0].check.trigger_coverage
    else {
        panic!("expected exact trigger coverage");
    };
    assert!(scans.exhaustive);
    assert_eq!(scans.responses[0].no_trigger, 1);
    let progress = compare_fairness_minimality(
        &document,
        "Progress",
        &settings,
        None,
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(progress.minimality, [FairnessMinimality::Violates]);
}

#[test]
fn reject_ambiguous_or_oversized_setting_universes() {
    let document = prepare(MODEL).unwrap();
    let wrong_axis_count = [
        SETTINGS[0],
        FairnessSetting {
            scenario: "Primary",
            coordinates: &[1],
        },
    ];
    let same_scenario = [
        SETTINGS[0],
        FairnessSetting {
            scenario: "Base",
            coordinates: &[1, 0],
        },
    ];
    let same_coordinates = [
        SETTINGS[0],
        FairnessSetting {
            scenario: "Primary",
            coordinates: &[0, 0],
        },
    ];
    let too_many_axes = [FairnessSetting {
        scenario: "Base",
        coordinates: &[0; FAIRNESS_AXIS_LIMIT + 1],
    }];
    let too_many_settings = [SETTINGS[0]; FAIRNESS_PROBE_LIMIT + 1];
    for invalid in [
        &[][..],
        &wrong_axis_count,
        &same_scenario,
        &same_coordinates,
        &too_many_axes,
        &too_many_settings,
    ] {
        let error = compare_fairness_minimality(
            &document,
            "Progress",
            invalid,
            None,
            &CheckOptions::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input);
    }
}
