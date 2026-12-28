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
