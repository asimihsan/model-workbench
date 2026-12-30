use super::{ROLLBACK, contrast};

#[test]
fn observing_the_rollback_path_reports_only_the_aligned_prefix() {
    let report = contrast(
        ROLLBACK,
        "ConvergedWhenQuiescent",
        "reorderable",
        "fifo",
        &["--observe", "pending", "--observe", "running"],
        0,
    );
    assert_eq!(
        report["request"]["observables"],
        serde_json::json!(["pending", "running"])
    );
    let observations = &report["assessment"]["observations"];
    assert_eq!(observations["scheduled_states"], 5);
    assert_eq!(observations["compared_states"], 3);
    for name in ["pending", "running"] {
        let row = observations["variables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap();
        assert_eq!(row["differing_states"], 0);
        assert!(row["first_different_state"].is_null());
        assert_eq!(row["last_state_differs"], false);
    }
    for (field, false_count) in [("scheduled_states", 999), ("compared_states", 0)] {
        let mut unsound = report.clone();
        unsound["assessment"]["observations"][field] = serde_json::json!(false_count);
        let tampered = serde_json::to_vec(&unsound).unwrap();
        assert!(model_workbench_protocol::contrast::v1::Report::decode(&tampered).is_err());
    }
}

#[test]
fn observation_requests_without_aligned_states_keep_only_the_requested_names() {
    let run = |baseline, alternative, options: &[&str], status| {
        contrast(
            ROLLBACK,
            "ConvergedWhenQuiescent",
            baseline,
            alternative,
            options,
            status,
        )
    };
    let no_failure = run("fifo", "reorderable", &["--observe", "pending"], 0);
    assert_eq!(
        no_failure["assessment"]["disposition"],
        "no_baseline_violation"
    );
    assert_eq!(
        no_failure["request"]["observables"],
        serde_json::json!(["pending"])
    );
    assert!(no_failure["assessment"].get("observations").is_none());

    let zero_budget = run(
        "reorderable",
        "fifo",
        &["--observe", "pending", "--work-limit", "0"],
        3,
    );
    assert_eq!(zero_budget["assessment"]["status"], "unstarted");
    assert_eq!(
        zero_budget["request"]["observables"],
        serde_json::json!(["pending"])
    );
    assert!(zero_budget["assessment"].get("observations").is_none());

    let default = run("reorderable", "fifo", &[], 0);
    assert!(default["request"].get("observables").is_none());
    assert!(default["assessment"].get("observations").is_none());
}

#[test]
fn a_blocked_prefix_cannot_claim_a_difference_at_its_last_state() {
    let mut report = contrast(
        ROLLBACK,
        "ConvergedWhenQuiescent",
        "reorderable",
        "fifo",
        &["--observe", "running"],
        0,
    );
    let row = &mut report["assessment"]["observations"]["variables"][0];
    assert_eq!(row["differing_states"], 0);
    row["last_state_differs"] = serde_json::json!(true);
    let bytes = serde_json::to_vec(&report).unwrap();
    assert!(model_workbench_protocol::contrast::v1::Report::decode(&bytes).is_err());
}

#[test]
fn variable_summaries_must_match_the_first_change_and_loop_closure() {
    use model_workbench_protocol::contrast::v1::Report;
    use serde_json::json;
    let report = contrast(
        include_str!("../../../workbench/tests/fixtures/behavior-contrast-prefix.model"),
        "Safe",
        "A",
        "B",
        &["--observe", "bad", "--observe", "phase"],
        0,
    );
    let row = &report["assessment"]["observations"]["variables"][0];
    assert_eq!(row["first_different_state"], 1);
    let mut changed = report.clone();
    let sample = &mut changed["assessment"]["observations"]["variables"][0]["first_difference"];
    let before = sample["baseline"].take();
    sample["baseline"] = sample["alternative"].take();
    sample["alternative"] = before;
    assert!(Report::decode(&serde_json::to_vec(&changed).unwrap()).is_err());
    let mut missing = report.clone();
    missing["assessment"]["observations"]["variables"][0] = json!({
        "name":"bad", "differing_states":0,"first_different_state":null,
        "last_state_differs":false, "first_difference":null
    });
    assert!(Report::decode(&serde_json::to_vec(&missing).unwrap()).is_err());

    let mut temporal = contrast(
        super::MUSEUM,
        "OpeningAppears",
        "AdvertiseCurrentHead",
        "AdvertiseSnapshotPosition",
        &["--observe", "displayPosition"],
        0,
    );
    assert_eq!(temporal["assessment"]["loop"]["closed"], true);
    let row = &mut temporal["assessment"]["observations"]["variables"][0];
    assert_eq!(row["differing_states"], 2);
    row["differing_states"] = json!(1);
    row["last_state_differs"] = json!(false);
    assert!(Report::decode(&serde_json::to_vec(&temporal).unwrap()).is_err());
}

#[test]
fn cutoff_before_and_after_the_initial_comparison_are_distinct() {
    use model_workbench_protocol::contrast::v1::Report;
    use serde_json::json;
    for (limit, compared) in [("249", 0), ("287", 1)] {
        let mut report = contrast(
            include_str!("../../../workbench/tests/fixtures/behavior-contrast-prefix.model"),
            "Safe",
            "A",
            "B",
            &[
                "--observe",
                "bad",
                "--observe",
                "phase",
                "--work-limit",
                limit,
            ],
            3,
        );
        let coverage = &mut report["assessment"]["observations"];
        assert_eq!(coverage["compared_states"], compared);
        coverage["compared_states"] = json!(1 - compared);
        for row in coverage["variables"].as_array_mut().unwrap() {
            row["last_state_differs"] = json!((compared == 0).then_some(false));
        }
        assert!(Report::decode(&serde_json::to_vec(&report).unwrap()).is_err());
    }
}
