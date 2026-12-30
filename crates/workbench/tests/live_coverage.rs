#![cfg(feature = "branch-observation-study")]
//! A passing implication alone cannot establish that its condition ever held.
use model_workbench_protocol::quality::live::{Branches, Report, Verdict};
use serde_json::{Value, json};

const SOURCE: &str = include_str!("../../../examples/rollback/rollback.model");
fn check(source: &str, scenario: &str, limit: u64) -> Report {
    let request = json!({"operation":"invariant_coverage","source":source,
        "scenario":scenario,"property":"ConvergedWhenQuiescent","work_limit":limit.to_string()});
    let response: Value =
        serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string())).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    let report: Report = serde_json::from_value(response["report"].clone()).unwrap();
    assert!(report.consistent(source), "{report:?}");
    assert_eq!(
        report.source_sha256,
        model_workbench::prepare(source).unwrap().source_sha256()
    );
    report
}

#[test]
fn rollback_preserves_absence_and_cutoff_boundaries() {
    let blocked = SOURCE.replace("when queueCanTake(", "when false and queueCanTake(");
    for (source, states, active) in [(SOURCE, 6, true), (blocked.as_str(), 3, false)] {
        let full = check(source, "fifo", 5_000_000);
        assert_eq!(full.verdict, Verdict::Holds);
        assert_eq!(full.states.0, states);
        let Branches::Observed {
            exhaustive: true,
            sites,
        } = &full.branches
        else {
            panic!("{full:?}")
        };
        assert_eq!(sites.len(), 1);
        let site = &sites[0];
        assert_eq!(
            &source[site.start..site.end],
            "Quiescent implies running == intent"
        );
        assert_eq!(site.entered, [true, active]);
        assert!(full.actions.exhaustive());
        let deliver = full
            .actions
            .rows()
            .iter()
            .find(|r| r.action == "deliver")
            .unwrap();
        assert_eq!(deliver.changing.0 > 0, active);
        assert_eq!(check(source, "fifo", full.work.0).verdict, Verdict::Holds);
        for limit in [0, full.work.0 - 1] {
            let short = check(source, "fifo", limit);
            assert_eq!(short.verdict, Verdict::Cutoff);
            assert!(!short.actions.exhaustive());
            assert!(matches!(
                short.branches,
                Branches::Observed {
                    exhaustive: false,
                    ..
                }
            ));
        }
    }
    let failure = check(SOURCE, "reorderable", 5_000_000);
    assert_eq!(failure.verdict, Verdict::Violation);
    assert!(!failure.actions.exhaustive());
}

use model_workbench_protocol::quality::live::{PendingFinding, PendingReport};

fn pending(source: &str, scenario: &str, property: &str, limit: u64) -> PendingReport {
    let request = json!({"operation":"pending_coverage","source":source,
        "scenario":scenario,"property":property,"work_limit":limit.to_string()});
    let response: Value =
        serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string())).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    let report: PendingReport = serde_json::from_value(response["report"].clone()).unwrap();
    assert!(report.consistent());
    report
}

#[test]
fn a_late_drop_does_not_exercise_recovery() {
    use PendingFinding::{Observed, OutsideOnly, Unknown};
    let starter = include_str!("../../../site/docs/backup-upload.model");
    let repair = include_str!("../../../site/docs/backup-reconnect.model");
    let broken = starter.replace("when uploaded and", "when not uploaded and");
    let run = |source, limit| pending(source, "Standard", "BackupFinishes", limit);
    for (source, expected) in [
        (
            starter,
            vec![("upload", Observed, 1), ("connectionDrops", OutsideOnly, 0)],
        ),
        (
            repair,
            vec![
                ("upload", Observed, 2),
                ("connectionDrops", Observed, 0),
                ("reconnect", Observed, 0),
            ],
        ),
    ] {
        let full = run(source, 5000);
        assert_eq!(full.verdict, Verdict::Holds);
        assert!(full.exhaustive);
        assert_eq!(
            full.findings()
                .map(|(r, f)| (r.action.as_str(), f, r.discharging.0))
                .collect::<Vec<_>>(),
            expected
        );
        for limit in [0, 1, full.work.0 - 1] {
            let partial = run(source, limit);
            assert_eq!(partial.verdict, Verdict::Cutoff);
            assert!(!partial.exhaustive);
            assert!(
                partial
                    .findings()
                    .all(|(_, f)| matches!(f, Unknown | Observed))
            );
        }
        assert!(run(source, full.work.0).exhaustive);
    }
    let failed = run(&broken, 5000);
    assert_eq!(failed.verdict, Verdict::Violation);
    assert!(!failed.exhaustive);
    assert!(
        failed
            .findings()
            .any(|(r, f)| r.action == "connectionDrops" && f == Observed)
    );
}

#[test]
fn hail_activity_depends_on_the_guard() {
    let garden = include_str!("../../../examples/outcome-inventory/garden.model");
    let late = garden.replace(
        "when hailPossible and not hailed",
        "when watered and hailPossible and not hailed",
    );
    for (source, finding) in [
        (garden, PendingFinding::Observed),
        (late.as_str(), PendingFinding::OutsideOnly),
    ] {
        let report = pending(source, "HailWithShed", "BedIsWatered", 100000);
        assert_eq!(
            report
                .findings()
                .find(|(r, _)| r.action == "hailFalls")
                .unwrap()
                .1,
            finding
        );
    }
}

#[test]
fn dependency_planning_cutoff_is_not_a_bad_request() {
    let startup = include_str!("../../../examples/startup/startup.model");
    for limit in [0, 1] {
        let report = pending(startup, "Fair", "EventuallyStarted", limit);
        assert_eq!(report.verdict, Verdict::Cutoff);
        assert_eq!(report.states.0, 0);
        assert_eq!(report.rows.len(), 2);
        assert!(!report.exhaustive);
        assert!(report.findings().all(|(_, f)| f == PendingFinding::Unknown));
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]
    #[test]
    fn coverage_reader_requires_named_consistent_evidence(
        temporal in proptest::bool::ANY,
        budget in 0u64..=1_000,
        index in 0usize..16,
    ) {
        use proptest::prop_assert;
        let (operation, source, scenario, property) = if temporal {
            ("pending_coverage", include_str!("../../../site/docs/backup-upload.model"), "Standard", "BackupFinishes")
        } else {
            ("invariant_coverage", SOURCE, "fifo", "ConvergedWhenQuiescent")
        };
        let mut session = model_workbench::wire::Session::default();
        let request = json!({"operation":operation,"source":source,"scenario":scenario,
            "property":property,"work_limit":budget.to_string()});
        let response: Value = serde_json::from_str(&session.execute_json(&request.to_string())).unwrap();
        let report = &response["report"];
        prop_assert!(session.matches_coverage(source, &report.to_string()));
        let changed_source = format!("{source} ");
        prop_assert!(!session.matches_coverage(&changed_source, &report.to_string()));
        let mut changed = report.clone();
        let rows = if temporal { &mut changed["rows"] } else { &mut changed["actions"]["rows"] };
        let position = index % rows.as_array().unwrap().len();
        let row = &mut rows[position];
        let original = row.clone();
        row["action"] = json!("replacementAction");
        prop_assert!(!session.matches_coverage(source, &changed.to_string()));
        let row = if temporal { &mut changed["rows"][position] } else { &mut changed["actions"]["rows"][position] };
        *row = original.clone();
        if temporal {
            row["discharging"] = json!((budget+1).to_string());
        } else {
            row["changing"] = json!((original["named"].as_str().unwrap().parse::<u64>().unwrap()+1).to_string());
        }
        prop_assert!(!session.matches_coverage(source, &changed.to_string()));
        let (rows, fields) = if temporal {
            (&mut changed["rows"], ["action","named","pending","discharging"])
        } else {
            (&mut changed["actions"]["rows"], ["action","named","changing","finding"])
        };
        rows[position] = json!(fields.map(|field| &original[field]));
        prop_assert!(!session.matches_coverage(source, &changed.to_string()));
        session.execute_json("{}");
        prop_assert!(!session.matches_coverage(source, &report.to_string()));
    }
}

#[test]
fn named_edges_share_the_invariant_work_budget() {
    let report = check(SOURCE, "fifo", 5_000_000);
    let named = report
        .actions
        .rows()
        .iter()
        .map(|row| row.named.0)
        .sum::<u64>();
    assert!(named > 1);
    for work in [0, named - 1] {
        let mut changed = serde_json::to_value(&report).unwrap();
        changed["work"] = json!(work.to_string());
        assert!(
            !serde_json::from_value::<Report>(changed)
                .unwrap()
                .consistent(SOURCE)
        );
    }
}
