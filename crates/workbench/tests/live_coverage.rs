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
