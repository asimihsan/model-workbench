use super::*;

fn run(args: impl Iterator<Item = String>) -> Result<Value, String> {
    let crate::cli::Command::Projection(args) = crate::cli::study_command("projection", args)?
    else {
        unreachable!("projection arguments");
    };
    super::run(args)
}

fn counterexample_trace(args: impl Iterator<Item = String>) -> Result<Vec<u8>, String> {
    let crate::cli::Command::ProjectionTrace(args) =
        crate::cli::study_command("projection-trace", args)?
    else {
        unreachable!("projection-trace arguments");
    };
    super::counterexample_trace(args)
}

#[test]
fn ordered_command_reports_representatives_and_checked_failure() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/ordered-request-queue/ordered_request_queue.model"
    );
    let request = |property| ["ordered", model, "Open", property, "1000000", "Request"];
    let measured = run(request("WithinCapacity").into_iter().map(str::to_owned));
    if crate::heap::allocator() != "system" {
        assert!(measured.unwrap_err().contains("system-allocator"));
        return;
    }
    let full = measured.unwrap();
    assert_eq!(full["outcome"], "holds");
    assert_eq!(full["count_basis"], "representative");
    assert_eq!(full["states"], "4");
    assert_eq!(full["generated_named_edges"], "9");
    assert_eq!(full["anonymous_sorts"], json!(["Request"]));

    let violation = run(request("NoDuplicates").into_iter().map(str::to_owned)).unwrap();
    assert_eq!(violation["outcome"], "violation");
    assert_eq!(violation["witness_depth"], 2);
    assert_eq!(violation["witness_actions"], json!(["submit", "submit"]));
    assert!(
        violation["replay_work"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            > 0
    );

    let missing_sort = request("WithinCapacity")
        .into_iter()
        .take(5)
        .map(str::to_owned);
    assert!(run(missing_sort).is_err());
}
#[test]
fn projected_classes_report_a_lifting_cutoff() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/approval-recording/approval_recording.model"
    );
    let result = run([
        "projected-classes",
        model,
        "Review",
        "RecordedMatchesEndorsement",
        "1",
        "Reviewer:FirstReviewer,SecondReviewer",
    ]
    .into_iter()
    .map(str::to_owned));
    if crate::heap::allocator() != "system" {
        assert!(result.unwrap_err().contains("system-allocator"));
        return;
    }
    let cutoff = result.unwrap();
    assert_eq!(cutoff["cutoff"], "planning");
    assert_eq!(cutoff["states"], "0");
    assert_eq!(cutoff["analysis_work"], cutoff["search_work"]);
    assert_eq!(
        cutoff["atom_classes"],
        json!([["Reviewer", ["FirstReviewer", "SecondReviewer"]]])
    );
}

#[test]
fn projection_only_cache_reports_representatives_without_a_class_argument() {
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/durable-inbox/durable_inbox.model"
    );
    let arguments = [
        "projected-empty-cache",
        source,
        "Safe",
        "AtMostOnce",
        "5000000",
    ];
    let sample = run(arguments.into_iter().map(str::to_owned));
    if crate::heap::allocator() != "system" {
        assert!(sample.unwrap_err().contains("system-allocator"));
        return;
    }
    let report = sample.unwrap();
    assert_eq!(report["outcome"], "holds");
    assert_eq!(report["count_basis"], "representative");
    assert_eq!(report["states"], "27");
    assert_eq!(report["generated_named_edges"], "72");
    assert!(report.get("atom_classes").is_none());
    let cache = &report["empty_cache"];
    assert!(cache["hits"].as_str().unwrap().parse::<u64>().unwrap() > 0);
    assert!(
        cache["charged_work"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            > 0
    );
    assert!(
        run(arguments
            .into_iter()
            .chain(["Request:First,Second"])
            .map(str::to_owned))
        .is_err()
    );
}

#[test]
fn delta_cache_reports_original_work_and_keeps_planning_cutoffs_explicit() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/durable-inbox/durable_inbox.model"
    );
    let run_inbox = |mode| {
        run([mode, model, "Safe", "AtMostOnce", "5000000"]
            .into_iter()
            .map(str::to_owned))
    };
    let sample = run_inbox("projected-delta-cache");
    if crate::heap::allocator() != "system" {
        assert!(sample.unwrap_err().contains("system-allocator"));
        return;
    }
    let report = sample.unwrap();
    let ordinary = run_inbox("projected").unwrap();
    for key in [
        "outcome",
        "states",
        "generated_named_edges",
        "work",
        "analysis_work",
        "replay_work",
    ] {
        assert_eq!(report[key], ordinary[key], "{key}");
    }
    assert_eq!(report["count_basis"], "representative");
    for counter in ["hits", "replayed_edges", "retained_delta_words"] {
        let value = report["delta_cache"][counter].as_str().unwrap();
        assert!(value.parse::<u64>().unwrap() > 0, "{counter}");
    }
    assert!(report.get("empty_cache").is_none());

    let class_model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/approval-recording/approval_recording.model"
    );
    let cutoff = run([
        "projected-classes-delta-cache",
        class_model,
        "Review",
        "RecordedMatchesEndorsement",
        "1",
        "Reviewer:FirstReviewer,SecondReviewer",
    ]
    .into_iter()
    .map(str::to_owned))
    .unwrap();
    assert_eq!(cutoff["cutoff"], "planning");
    assert_eq!(cutoff["analysis_work"], cutoff["search_work"]);
    assert_eq!(cutoff["delta_cache"], Value::Null);
}

#[test]
fn class_membership_preserves_fallback_counts_and_exposes_planning_cutoffs() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/authorization-scale/approval_membership_control.model"
    );
    let measure = |mode, budget| {
        run([
            mode,
            model,
            "Review",
            "RecordedMatchesEndorsement",
            budget,
            "Reviewer:FirstReviewer,SecondReviewer",
        ]
        .into_iter()
        .map(str::to_owned))
    };
    let indexed = measure("projected-classes-membership", "1000000");
    if crate::heap::allocator() != "system" {
        assert!(indexed.unwrap_err().contains("system-allocator"));
        return;
    }
    let nested_model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/approval-recording/approval_recording.model"
    );
    let rejected = run([
        "projected-classes-prefix",
        nested_model,
        "Review",
        "RecordedMatchesEndorsement",
        "1000000",
        "Reviewer:FirstReviewer,SecondReviewer",
    ]
    .into_iter()
    .map(str::to_owned))
    .unwrap_err();
    assert!(rejected.contains("Unsupported"));
    let indexed = indexed.unwrap();
    let prefix = measure("projected-classes-prefix", "1000000").unwrap();
    assert_eq!(indexed["outcome"], "holds");
    assert_eq!(indexed["states"], "5");
    assert_eq!(indexed["generated_named_edges"], "6");
    for key in [
        "outcome",
        "states",
        "generated_named_edges",
        "binding_candidates",
        "prefix_rejections",
    ] {
        assert_eq!(indexed[key], prefix[key], "{key}");
    }
    assert_eq!(indexed["binding_candidates"], "14");
    assert_eq!(indexed["prefix_rejections"], "5");
    assert_eq!(
        indexed["binding_execution"],
        json!({
            "requested": "membership",
            "planned_actions": {"enumerate": "1", "prefix": "1", "membership": "0"},
            "started_groups": {"enumerate": "5", "prefix": "5", "membership": "0"},
        })
    );
    let cutoff = measure("projected-classes-membership", "1").unwrap();
    assert_eq!(cutoff["cutoff"], "planning");
    assert_eq!(cutoff["binding_candidates"], "0");
    assert_eq!(cutoff["prefix_rejections"], "0");
    assert!(cutoff.get("binding_execution").is_none());

    let cached = measure("projected-classes-indexed-empty-cache", "1000000").unwrap();
    for key in [
        "outcome",
        "states",
        "generated_named_edges",
        "work",
        "analysis_work",
        "replay_work",
        "binding_candidates",
        "prefix_rejections",
    ] {
        assert_eq!(cached[key], indexed[key], "{key}");
    }
    assert_eq!(cached["empty_cache"]["hits"], "4");
    assert_eq!(cached["empty_cache"]["retained_keys"], "3");
    assert_eq!(cached["empty_cache"]["retained_ordinals"], "5");
    let cutoff = measure("projected-classes-indexed-empty-cache", "1").unwrap();
    assert_eq!(cutoff["cutoff"], "planning");
    assert_eq!(cutoff["binding_candidates"], "0");
    assert!(cutoff["empty_cache"].is_null());
    assert_eq!(
        cutoff["cache_execution"]["availability"]["status"],
        "not_planned"
    );
}

#[test]
fn trace_command_reports_cutoff_and_writes_a_replayable_path_only_on_failure() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/durable-inbox/durable_inbox.model"
    );
    let source = fs::read_to_string(model).unwrap();
    let trace = |scenario, limit| {
        counterexample_trace(
            [model, scenario, "AtMostOnce", limit]
                .into_iter()
                .map(str::to_owned),
        )
    };
    assert!(trace("Safe", "5000000").unwrap_err().contains("held"));
    assert!(trace("Forgotten", "0").unwrap_err().contains("Planning"));
    let bytes = trace("Forgotten", "5000000").unwrap();
    let document = prepare(&source).unwrap();
    let checked = replay(&document, &bytes, Some(5_000_000)).unwrap();
    assert_eq!(checked.selection.scenario, "Forgotten");
    assert!(!checked.witness.steps.is_empty());
}

#[test]
fn ordered_classes_report_explicit_empty_cache_limits() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/authorization-scale/approval_membership_control.model"
    );
    let run_with = |mode, suffix: &[&str]| {
        run([
            mode,
            model,
            "Review",
            "RecordedMatchesEndorsement",
            "1000000",
            "Reviewer:FirstReviewer,SecondReviewer",
        ]
        .into_iter()
        .chain(suffix.iter().copied())
        .map(str::to_owned))
    };
    let no_cache = ["--empty-cache-limits=0,0"];
    assert!(run_with("projected-classes", &no_cache).is_err());
    assert!(
        run_with(
            "projected-classes-empty-cache",
            &["--empty-cache-limits=16385,0"]
        )
        .is_err()
    );
    assert!(run_with("projected-classes-empty-cache", &[no_cache[0], no_cache[0]]).is_err());
    if crate::heap::allocator() != "system" {
        return;
    }
    let bounded = run_with("projected-classes-empty-cache", &no_cache).unwrap();
    let reference = run_with("projected-classes", &[]).unwrap();
    for key in [
        "outcome",
        "states",
        "generated_named_edges",
        "work",
        "analysis_work",
        "replay_work",
    ] {
        assert_eq!(bounded[key], reference[key], "{key}");
    }
    assert_eq!(
        bounded["empty_cache_limits"],
        json!({"keys":"0","ordinals":"0"})
    );
    assert_eq!(bounded["empty_cache"]["retained_keys"], "0");
    assert_eq!(bounded["empty_cache"]["retained_ordinals"], "0");
    assert_eq!(bounded["empty_cache"]["hits"], "0");
}

#[test]
fn membership_index_and_empty_cache_are_active_in_one_search() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/authorization-scale/index_cache_control.model"
    );
    let measure = |mode, extra: &[&str]| {
        run([
            mode,
            model,
            "Queued",
            "DeliveryRequiresTicket",
            "1000000",
            "Peer:First,Second",
        ]
        .into_iter()
        .chain(extra.iter().copied())
        .map(str::to_owned))
    };
    let indexed = measure("projected-classes-membership", &[]);
    if crate::heap::allocator() != "system" {
        assert!(indexed.unwrap_err().contains("system-allocator"));
        return;
    }
    let indexed = indexed.unwrap();
    let prefix = measure("projected-classes-prefix", &[]).unwrap();
    let cached = measure("projected-classes-indexed-empty-cache", &[]).unwrap();
    // Two representatives each have one valid deliver binding and no
    // reject bindings. The second reject group reuses the first's result.
    assert_eq!(prefix["binding_candidates"], "8");
    assert_eq!(indexed["binding_candidates"], "2");
    assert_eq!(cached["outcome"], "holds");
    assert_eq!(cached["states"], "2");
    assert_eq!(cached["generated_named_edges"], "2");
    assert_eq!(cached["empty_cache"]["hits"], "1");
    assert_eq!(cached["empty_cache"]["retained_keys"], "1");
    assert_eq!(cached["empty_cache"]["retained_ordinals"], "1");
    assert_eq!(
        cached["cache_execution"],
        json!({
            "requested": "empty_groups",
            "availability": {"status": "ready", "eligible_actions": "2", "retention_disabled": false},
            "retention_limited_groups": "0",
        })
    );
    assert!(indexed.get("cache_execution").is_none());
    assert_eq!(
        cached["binding_execution"],
        json!({
            "requested": "membership",
            "planned_actions": {"enumerate": "0", "prefix": "0", "membership": "2"},
            "started_groups": {"enumerate": "0", "prefix": "0", "membership": "3"},
        })
    );
    assert_eq!(
        indexed["binding_execution"]["started_groups"]["membership"],
        "4"
    );
    let disabled = measure(
        "projected-classes-indexed-empty-cache",
        &["--empty-cache-limits=0,0"],
    )
    .unwrap();
    assert_eq!(disabled["empty_cache"]["hits"], "0");
    assert_eq!(
        disabled["cache_execution"]["availability"]["retention_disabled"],
        true
    );
    assert_eq!(disabled["cache_execution"]["retention_limited_groups"], "0");
    assert_eq!(disabled["binding_execution"], indexed["binding_execution"]);
    for key in [
        "outcome",
        "states",
        "generated_named_edges",
        "work",
        "analysis_work",
        "replay_work",
        "binding_candidates",
        "prefix_rejections",
    ] {
        assert_eq!(cached[key], indexed[key], "{key}");
    }
}

#[test]
fn invalid_projection_args_fail_before_reading_the_model() {
    for (mode, operands, expected) in [
        (
            "ordinary",
            vec!["--empty-cache-limits=0,1"],
            "requires a class empty-cache mode",
        ),
        (
            "projected-symmetry",
            vec!["Role", "First"],
            "operands do not match",
        ),
        ("projected-classes", vec!["Role:"], "expected an enum class"),
        (
            "projected-classes-empty-cache",
            vec![
                "Role:First,Second",
                "--empty-cache-limits=0,1",
                "--empty-cache-limits=2,3",
            ],
            "cannot be used multiple times",
        ),
    ] {
        let args = [mode, "does-not-exist.model", "S", "P", "0"]
            .into_iter()
            .chain(operands);
        let diagnostic = run(args.map(str::to_owned)).unwrap_err();
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
}
