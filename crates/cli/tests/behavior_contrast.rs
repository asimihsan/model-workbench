use std::{fs, path::Path, process::Command};

use serde_json::Value;

#[path = "behavior_contrast/delivery_walkthrough.rs"]
mod delivery_walkthrough;

const ROLLBACK: &str = include_str!("../../../examples/rollback/rollback.model");
const MUSEUM: &str = include_str!("../../../examples/museum-directory/museum_directory.model");

fn contrast(
    source: &str,
    property: &str,
    baseline: &str,
    alternative: &str,
    extra: &[&str],
    exit: i32,
) -> Value {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("example.model");
    fs::write(&model, source).unwrap();
    let output = execute(&model, property, baseline, alternative, extra);
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn execute(
    model: &Path,
    property: &str,
    baseline: &str,
    alternative: &str,
    extra: &[&str],
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("contrast")
        .arg(model)
        .args([
            "--mode",
            "behavior",
            "--property",
            property,
            "--baseline",
            baseline,
            "--alternative",
            alternative,
            "--json",
        ])
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn rollback_call_three_is_blocked_at_fifo_state_two() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("rollback.model");
    fs::write(&model, ROLLBACK).unwrap();
    let traces = root.path().join("traces");
    let output = execute(
        &model,
        "ConvergedWhenQuiescent",
        "reorderable",
        "fifo",
        &["--trace-dir", traces.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["request"]["mode"], "behavior");
    assert_eq!(report["baseline"]["result"]["verdict"], "violation");
    assert_eq!(report["baseline"]["replay"]["status"], "verified");
    assert_eq!(report["input_changes"]["bindings"][0]["name"], "order");
    assert_eq!(report["assessment"]["disposition"], "blocked");
    let path = &report["assessment"]["path"];
    assert_eq!(path["completed_steps"], 2);
    assert!(path["first_different_state"].is_null());
    assert_eq!(path["blocked_step"]["call"], 3);
    assert_eq!(path["blocked_step"]["source_state"], 2);
    assert_eq!(path["blocked_step"]["action"], "deliver");
    assert_eq!(
        path["blocked_step"]["arguments"][0]["value"]["value"]["name"],
        "RollbackCommand"
    );
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");
    assert_eq!(report["alternative"]["result"]["stats"]["states"], "6");
    assert_eq!(report["baseline"]["replay"]["calls"], 4);

    // Exercise the saved artifact and the reachability control from the README.
    let trace = traces.join("01-baseline.trace.json");
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(&model)
        .arg(trace)
        .output()
        .unwrap();
    assert_eq!(replay.status.code(), Some(0), "{replay:?}");

    let reachability = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args(["--scenario", "fifo", "--property", "Quiescent", "--json"])
        .output()
        .unwrap();
    assert_eq!(reachability.status.code(), Some(0), "{reachability:?}");
    let reachability: Value = serde_json::from_slice(&reachability.stdout).unwrap();
    assert_eq!(reachability["result"]["verdict"], "found");
}

#[test]
fn museum_install_changes_the_display_position_at_state_three() {
    let report = contrast(
        MUSEUM,
        "ContentMatchesPosition",
        "AdvertiseCurrentHead",
        "AdvertiseSnapshotPosition",
        &[],
        0,
    );
    let path = &report["assessment"]["path"];
    assert_eq!(report["assessment"]["disposition"], "no_violation_on_path");
    assert_eq!(path["completed_steps"], 3);
    assert_eq!(path["first_different_state"], 3);
    assert_eq!(path["first_difference"]["total_changed"], 1);
    assert_eq!(
        path["first_difference"]["changes"][0]["name"],
        "displayPosition"
    );
    assert_eq!(
        path["first_difference"]["changes"][0]["baseline"]["value"]["name"],
        "Opening"
    );
    assert_eq!(
        path["first_difference"]["changes"][0]["alternative"]["value"]["name"],
        "BeforeOpening"
    );
    assert_eq!(
        report["assessment"]["property"]["first_truth_difference"],
        serde_json::json!({"state": 3, "baseline": false, "alternative": true})
    );
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");
}

#[test]
fn incompatible_queries_are_rejected_before_work() {
    let report = contrast(
        ROLLBACK,
        "Quiescent",
        "reorderable",
        "fifo",
        &["--work-limit", "0"],
        2,
    );
    assert_eq!(report["diagnostic"]["kind"], "unsupported");
    assert_eq!(report["work"], "0");
    assert!(report["baseline"].is_null());
}

#[test]
fn changing_only_the_property_can_change_initial_truth_without_changing_states() {
    let source = r"
model TruthOnly {
  const policy: Bool
  var ready: Bool
  init { ready }
  invariant Safe = policy
  scenario A { bind policy = false }
  scenario B { bind policy = true }
  check Safe in A
  check Safe in B
}
";
    let report = contrast(source, "Safe", "A", "B", &[], 0);
    assert_eq!(report["input_changes"]["transition_system"], "may_differ");
    assert_eq!(report["assessment"]["path"]["completed_steps"], 0);
    assert!(report["assessment"]["path"]["first_different_state"].is_null());
    assert_eq!(
        report["assessment"]["property"]["first_truth_difference"],
        serde_json::json!({"state": 0, "baseline": false, "alternative": true})
    );
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");
}

#[test]
fn a_blocked_call_does_not_erase_an_earlier_failure() {
    let source = include_str!("../../workbench/tests/fixtures/behavior-contrast-prefix.model");
    let report = contrast(source, "Safe", "A", "B", &[], 0);
    assert_eq!(report["assessment"]["disposition"], "survives");
    assert_eq!(report["assessment"]["path"]["status"], "blocked");
    assert_eq!(report["assessment"]["path"]["blocked_step"]["call"], 3);
    assert_eq!(report["assessment"]["property"]["first_false_state"], 1);
    assert_eq!(
        report["assessment"]["property"]["final_alternative_truth"],
        true
    );
    assert_eq!(report["alternative"]["result"]["verdict"], "violation");
}

#[test]
fn museum_changes_tail_enabledness_without_changing_fairness_declarations() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("museum.model");
    let trace = root.path().join("selected.trace.json");
    fs::write(&model, MUSEUM).unwrap();
    let document = model_workbench::prepare(MUSEUM).unwrap();
    let property = "OpeningAppears";
    let baseline = "AdvertiseCurrentHead";
    let alternative = "AdvertiseSnapshotPosition";
    let mut checked = model_workbench::check(&document, baseline, property, None).unwrap();
    let steps = &checked.witness.as_ref().unwrap().steps;
    assert_eq!(
        steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        [
            "capture",
            "openGallery",
            "install",
            model_workbench::STUTTER_ACTION
        ]
    );
    let lasso = checked.lasso.as_mut().unwrap();
    assert_eq!(lasso.loop_start, 3);
    lasso.trigger = 2;
    let bytes = model_workbench::encode_trace(&checked).unwrap();
    assert!(model_workbench::replay(&document, &bytes, None).is_ok());
    fs::write(&trace, &bytes).unwrap();
    let trace_path = trace.to_str().unwrap();
    let output = execute(
        &model,
        property,
        baseline,
        alternative,
        &["--baseline-trace", trace_path],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["input_changes"]["fairness"],
        serde_json::json!({"added": [], "removed": []})
    );
    let assessment = &report["assessment"];
    assert_eq!(assessment["disposition"], "excluded_by_fairness");
    assert_eq!(assessment["loop"]["closed"], true);
    assert_eq!(assessment["loop"]["trigger"], 2);
    assert_eq!(assessment["loop"]["start"], 3);
    assert_eq!(assessment["loop"]["positions"], 1);
    assert_eq!(assessment["property"]["trigger_truth"], true);
    assert!(assessment["property"]["first_response"].is_null());
    assert_eq!(
        assessment["path"]["first_difference"]["changes"][0]["name"],
        "displayPosition"
    );
    let rejected = &assessment["fairness"]["rejected"];
    assert_eq!(rejected.as_array().unwrap().len(), 1);
    assert_eq!(rejected[0]["action"], "applyTail");
    assert_eq!(
        rejected[0]["enabled_count"],
        assessment["loop"]["positions"]
    );
    assert_eq!(rejected[0]["occurrence_count"], 0);
    assert_eq!(rejected[0]["enabled_at"], serde_json::json!([3]));
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");
    let full = model_workbench::assess_behavior_contrast(
        &document,
        property,
        baseline,
        alternative,
        &model_workbench::ContrastOptions {
            baseline_trace: Some(&bytes),
            ..Default::default()
        },
    )
    .unwrap();
    let before_assessment: u64 = full
        .stages
        .iter()
        .take_while(|stage| stage.stage != model_workbench::ContrastStage::Assessment)
        .map(|stage| stage.charged.unwrap())
        .sum();
    let limit = (before_assessment + 1).to_string();
    let output = execute(
        &model,
        property,
        baseline,
        alternative,
        &["--baseline-trace", trace_path, "--work-limit", &limit],
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["assessment"]["status"], "cutoff");
    assert!(report["assessment"]["disposition"].is_null());
    assert_eq!(report["assessment"]["property"]["trigger"], 2);
    assert_eq!(report["assessment"]["loop"]["start"], 3);
    assert!(report["assessment"]["loop"]["closed"].is_null());
}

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
fn waiting_for_replication_blocks_the_tombstone_compaction_failure() {
    const SOURCE: &str = include_str!("../../../examples/tombstone-repair/tombstone_repair.model");
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("tombstone_repair.model");
    fs::write(&model, SOURCE).unwrap();
    let checks = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args(["--all", "--json"])
        .output()
        .unwrap();
    assert_eq!(checks.status.code(), Some(0), "{checks:?}");
    let checks: Value = serde_json::from_slice(&checks.stdout).unwrap();
    let rows = checks["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert!(rows.iter().all(|row| row["result"]["judgement"] == "met"));

    let traces = root.path().join("traces");
    let output = execute(
        &model,
        "NoResurrection",
        "LocalCompaction",
        "AcknowledgedCompaction",
        &["--trace-dir", traces.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["baseline"]["result"]["verdict"], "violation");
    assert_eq!(report["baseline"]["replay"]["status"], "verified");
    assert_eq!(report["assessment"]["disposition"], "blocked");
    let path = &report["assessment"]["path"];
    assert_eq!(path["completed_steps"], 1);
    assert_eq!(path["blocked_step"]["call"], 2);
    assert_eq!(path["blocked_step"]["source_state"], 1);
    assert_eq!(path["blocked_step"]["action"], "compact");
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");

    let document = model_workbench::prepare(SOURCE).unwrap();
    let trace = fs::read(traces.join("01-baseline.trace.json")).unwrap();
    let replay = model_workbench::replay(&document, &trace, None).unwrap();
    let actions: Vec<_> = replay
        .witness
        .steps
        .iter()
        .map(|step| step.action.as_str())
        .collect();
    assert_eq!(actions, ["deleteKey", "compact", "repair"]);

    // The standalone oracle enumerates both full graphs. An invariant with
    // a counterexample stops early, so compare the exhaustive checks instead.
    for (scenario, states, edges) in [("LocalCompaction", 9, 13), ("AcknowledgedCompaction", 7, 9)]
    {
        let checked =
            model_workbench::check(&document, scenario, "ReplacementStays", None).unwrap();
        assert_eq!(checked.outcome, model_workbench::Outcome::Holds);
        assert_eq!(
            (checked.stats.states, checked.stats.named_edges),
            (states, edges)
        );
    }
}

#[test]
fn contrast_diagram_is_saved_without_clobbering_existing_output() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("rollback.model");
    let drawing = root.path().join("contrast.mmd");
    let style = root.path().join("style.json");
    fs::write(
        &style,
        r#"{
        "actions": {"deliver": {"from": "Default", "label": "uses {id} {unknown} {id}"}},
        "values": {"Upgrade": "<br/>;{id}"}
    }"#,
    )
    .unwrap();
    fs::write(&model, ROLLBACK).unwrap();
    let run = || {
        execute(
            &model,
            "ConvergedWhenQuiescent",
            "reorderable",
            "fifo",
            &[
                "--mermaid",
                drawing.to_str().unwrap(),
                "--caption",
                "One rollback schedule",
                "--diagram-style",
                style.to_str().unwrap(),
                "--lane",
                "deliver=Courier:Replica",
            ],
        )
    };
    let output = run();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["diagram"]["status"], "saved");
    let decoded = model_workbench_protocol::contrast::v1::Report::decode(&output.stdout).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), report);
    let initial = fs::read_to_string(&drawing).unwrap();
    assert!(initial.contains("One rollback schedule"));
    assert!(initial.contains("as Courier"));
    assert!(initial.contains("as Replica"));
    assert!(!initial.contains("as Default"));
    assert!(initial.contains("uses #lt;br/#gt;#59;{id} {unknown} #lt;br/#gt;#59;{id}"));
    assert!(initial.contains("fifo cannot take this call"));
    assert!(initial.contains("This diagram shows one schedule."));
    let output = run();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["diagram"]["status"], "failed");
    let decoded = model_workbench_protocol::contrast::v1::Report::decode(&output.stdout).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), report);
    assert_eq!(fs::read_to_string(&drawing).unwrap(), initial);
}
