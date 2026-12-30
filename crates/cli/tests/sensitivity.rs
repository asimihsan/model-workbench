use std::{fs, process::Command};

use serde_json::Value;

const DEVICE_LOG: &str = include_str!("../../workbench/tests/fixtures/device_log.model");

#[test]
fn prints_a_scoped_single_removal_and_saves_replayable_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("device.model");
    fs::write(&model, DEVICE_LOG).unwrap();

    let invoke = |budget: &str, json_flag: &str| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("sensitivity")
            .arg(&model)
            .args([
                "--scenario",
                "Proposed",
                "--property",
                "Arrives",
                "--property",
                "NothingSkipped",
                "--rules",
                "asksOnTimer",
                "--work-limit",
                budget,
                "--cell-work-limit",
                "10000000",
                "--trace-dir",
            ])
            .arg(directory.path())
            .arg(json_flag)
            .output()
            .unwrap()
    };
    let output = invoke("10000000", "--json");
    assert_eq!(
        output.status.code(),
        Some(1),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/rule-sensitivity/v4");
    assert_eq!(report["rows"][0]["cells"][0]["status"], "holds");
    assert_eq!(report["rows"][1]["identity"]["removed"][0], "asksOnTimer");
    assert_eq!(report["rows"][1]["cells"][0]["status"], "violation");
    assert_eq!(report["rows"][1]["cells"][1]["status"], "holds");
    let evidence = &report["rows"][1]["cells"][0]["evidence"];
    assert_eq!(evidence["status"], "verified");
    let replayed = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(
            directory
                .path()
                .join(evidence["model_file"].as_str().unwrap()),
        )
        .arg(
            directory
                .path()
                .join(evidence["trace_file"].as_str().unwrap()),
        )
        .output()
        .unwrap();
    assert!(
        replayed.status.success(),
        "{:?}",
        String::from_utf8_lossy(&replayed.stderr)
    );

    let repeated = invoke("10000000", "--json");
    assert_eq!(repeated.status.code(), Some(2));
    let retained: Value = serde_json::from_slice(&repeated.stdout).unwrap();
    assert_eq!(retained["rows"][1]["cells"][0]["status"], "violation");
    assert_eq!(
        retained["rows"][1]["cells"][0]["evidence"]["status"],
        "verified"
    );
    assert!(retained["rows"][1]["cells"][0]["evidence"]["artifact_error"].is_string());
    assert_eq!(
        retained["rows"][1]["cells"][0]["evidence"]["trace_sha256"],
        evidence["trace_sha256"]
    );

    let partial = invoke("0", "--json-v1");
    assert_eq!(partial.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/rule-sensitivity/v1");
    assert!(report.get("rule_removals").is_none());
    assert_eq!(report["rows"][0]["cells"][0]["status"], "unstarted");
    assert_eq!(report["rows"][1]["cells"][0]["status"], "unstarted");
}

#[test]
fn empty_quantification_is_distinct_from_an_unreached_trigger() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("coverage.model");
    fs::write(
        &model,
        r"
model TriggerCoverage {
    sig Client
    const rule: Bool
    var ready: Bool
    init { ready }
    temporal Empty = all c in Client: always(true implies eventually(ready))
    temporal Absent = always(not ready implies eventually(ready))
    scenario S { scope Client = exactly 0 bind rule = true }
}",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("sensitivity")
        .arg(model)
        .args([
            "--scenario",
            "S",
            "--property",
            "Empty",
            "--property",
            "Absent",
            "--rules",
            "rule",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let baseline = &report["rows"][0]["cells"];
    assert_eq!(baseline[0]["status"], "holds");
    assert_eq!(baseline[0]["trigger"], "absent");
    assert_eq!(baseline[1]["status"], "holds");
    assert_eq!(baseline[1]["trigger"], "unknown");
}

#[test]
fn compares_joint_removals_and_operating_conditions_through_the_cli() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("device.model");
    fs::write(&model, DEVICE_LOG).unwrap();
    let invoke = |options: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("sensitivity")
            .arg(&model)
            .args(options)
            .args(["--work-limit", "100000000", "--cell-work-limit", "10000000"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{:?}", output);
        output
    };
    let pair_options = [
        "--scenario",
        "Proposed",
        "--rules",
        "onlyForward,answerNamesBase",
        "--pairs",
        "--property",
        "NeverBack",
    ];
    let text = invoke(&pair_options);
    assert!(
        String::from_utf8_lossy(&text.stdout)
            .contains("Proposed\tanswerNamesBase, onlyForward\tViolation (joint violation)")
    );
    let pair = invoke(
        &[
            pair_options.as_slice(),
            &["--trace-dir", directory.path().to_str().unwrap(), "--json"],
        ]
        .concat(),
    );
    let pair: Value = serde_json::from_slice(&pair.stdout).unwrap();
    assert_eq!(pair["schema"], "model-workbench/rule-sensitivity/v4");
    let effects = pair["rule_removals"].as_array().unwrap();
    assert_eq!(effects[0]["outcome"], "unchanged");
    assert_eq!(effects[1]["outcome"], "unchanged");
    assert_eq!(effects[2]["outcome"], "changed");
    let rows = pair["rows"].as_array().unwrap();
    for (row, (removed, verdict, interaction)) in rows.iter().zip([
        (serde_json::json!([]), "holds", Value::Null),
        (serde_json::json!(["answerNamesBase"]), "holds", Value::Null),
        (serde_json::json!(["onlyForward"]), "holds", Value::Null),
        (
            serde_json::json!(["answerNamesBase", "onlyForward"]),
            "violation",
            serde_json::json!("joint_violation"),
        ),
    ]) {
        assert_eq!(row["identity"]["removed"], removed);
        assert_eq!(row["cells"][0]["status"], verdict);
        assert_eq!(row["cells"][0]["interaction"], interaction);
    }
    assert_eq!(rows.len(), 4);
    let evidence = &rows[3]["cells"][0]["evidence"];
    assert_eq!(evidence["status"], "verified");
    assert_eq!(evidence["model_file"], "003.model");
    assert_eq!(evidence["trace_file"], "003-000.trace.json");
    let variant = directory
        .path()
        .join(evidence["model_file"].as_str().unwrap());
    let trace = directory
        .path()
        .join(evidence["trace_file"].as_str().unwrap());
    for (source, expected_exit) in [(&variant, 0), (&model, 2)] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("replay")
            .arg(source)
            .arg(&trace)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected_exit), "{:?}", output);
        if expected_exit == 0 {
            assert!(String::from_utf8_lossy(&output.stdout).contains("verdict=valid-replay"));
        } else {
            assert!(
                String::from_utf8_lossy(&output.stderr)
                    .contains("trace source digest does not match this model")
            );
        }
    }

    let environments = invoke(&[
        "--scenario",
        "RivalGreeted",
        "--scenario",
        "Rival",
        "--rules",
        "asksOnStart",
        "--property",
        "Arrives",
        "--json",
    ]);
    let environments: Value = serde_json::from_slice(&environments.stdout).unwrap();
    let actual: Vec<_> = environments["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["identity"]["scenario"].as_str().unwrap(),
                row["identity"]["removed"].as_array().unwrap().len(),
                row["cells"][0]["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            ("Rival", 0, "holds"),
            ("Rival", 1, "violation"),
            ("RivalGreeted", 0, "holds"),
            ("RivalGreeted", 1, "holds"),
        ]
    );
    assert_eq!(
        environments["rows"][1]["cells"][0]["evidence"]["status"],
        "verified"
    );
}

#[test]
fn distinguishes_exercised_faults_from_guarantee_failures_and_missing_triggers() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("activation.model");
    fs::write(
        &model,
        r"
model FaultActivation {
    const safeguard: Bool
    const traffic: Bool
    enum Progress { Ready, Faulted, Ignored }
    var progress: Progress
    init { progress == Ready }
    action miss() when not safeguard and traffic and progress == Ready { progress := Faulted }
    invariant FaultAbsent = progress != Faulted
    invariant Safe = true
    temporal NeverTriggered = always((progress == Ignored) implies eventually(progress == Faulted))
    temporal InvalidActivation = always((progress == Ready) implies eventually(progress == Ready))
    scenario Active { bind safeguard = true bind traffic = true }
    scenario Quiet { bind safeguard = true bind traffic = false }
}",
    )
    .unwrap();
    let invoke =
        |activation: &str, budget: &str, cell_budget: &str, trace_dir: &std::path::Path| {
            Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("sensitivity")
                .arg(&model)
                .args([
                    "--scenario",
                    "Quiet",
                    "--scenario",
                    "Active",
                    "--rules",
                    "safeguard",
                    "--property",
                    "Safe",
                    "--property",
                    "NeverTriggered",
                    "--activation-invariant",
                    activation,
                    "--work-limit",
                    budget,
                    "--cell-work-limit",
                    cell_budget,
                    "--trace-dir",
                    trace_dir.to_str().unwrap(),
                    "--json",
                ])
                .output()
                .unwrap()
        };

    let full = invoke("FaultAbsent", "5000000", "1000000", directory.path());
    assert_eq!(full.status.code(), Some(0), "{full:?}");
    let full: Value = serde_json::from_slice(&full.stdout).unwrap();
    let comparison = &full["rule_removals"][0];
    assert_eq!(comparison["outcome"], "changed");
    assert_eq!(comparison["complete"], true);
    assert_eq!(
        comparison["scenarios"][0]["measures"][0]["fault_activation"],
        "changed"
    );
    assert_eq!(
        comparison["scenarios"][1]["measures"][0]["fault_activation"],
        "unchanged"
    );
    assert_eq!(
        comparison["scenarios"][0]["measures"][0]["verdict"],
        "not_applicable"
    );
    let rows = full["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for (i, row) in rows.iter().enumerate() {
        let cells = row["cells"].as_array().unwrap();
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[0]["property"], "FaultAbsent");
        assert_eq!(
            cells[0]["fault_activation"],
            if i == 1 { "exercised" } else { "unexercised" }
        );
        assert_eq!(
            cells[0]["status"],
            if i == 1 { "violation" } else { "holds" }
        );
        assert_eq!(cells[1]["property"], "NeverTriggered");
        assert_eq!(cells[1]["status"], "holds");
        assert_eq!(cells[1]["trigger"], "absent");
        assert_eq!(cells[2]["property"], "Safe");
        assert_eq!(cells[2]["status"], "holds");
        assert!(cells[2].get("fault_activation").is_none());
    }
    let exercised = &rows[1];
    assert_eq!(exercised["identity"]["scenario"], "Active");
    assert_eq!(rows[3]["identity"]["scenario"], "Quiet");
    assert_eq!(
        exercised["identity"]["removed"],
        serde_json::json!(["safeguard"])
    );
    let witness = &exercised["cells"][0]["evidence"];
    assert_eq!(witness["status"], "verified");
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(
            directory
                .path()
                .join(witness["model_file"].as_str().unwrap()),
        )
        .arg(
            directory
                .path()
                .join(witness["trace_file"].as_str().unwrap()),
        )
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");

    let end: u64 = full["charged_work"].as_str().unwrap().parse().unwrap();
    let fresh_evidence = tempfile::tempdir().unwrap();
    let partial = invoke(
        "FaultAbsent",
        &(end - 1).to_string(),
        "1000000",
        fresh_evidence.path(),
    );
    assert_eq!(partial.status.code(), Some(3), "{partial:?}");
    let partial: Value = serde_json::from_slice(&partial.stdout).unwrap();
    let comparison = &partial["rule_removals"][0];
    assert_eq!(comparison["outcome"], "changed");
    assert_eq!(comparison["complete"], false);
    assert_eq!(
        comparison["scenarios"][0]["measures"][0]["fault_activation"],
        "changed"
    );

    let rejected = invoke("InvalidActivation", "5000000", "1000000", directory.path());
    assert_eq!(rejected.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("requires a state invariant"));

    for (budget, cell_budget, status) in
        [("0", "1000000", "unstarted"), ("5000000", "1", "unknown")]
    {
        let incomplete = invoke("FaultAbsent", budget, cell_budget, directory.path());
        assert_eq!(incomplete.status.code(), Some(3), "{incomplete:?}");
        let incomplete: Value = serde_json::from_slice(&incomplete.stdout).unwrap();
        assert_eq!(incomplete["rule_removals"][0]["outcome"], "unresolved");
        assert_eq!(incomplete["rule_removals"][0]["complete"], false);
        assert_eq!(
            incomplete["rows"][1]["cells"][0]["fault_activation"],
            status
        );
    }
}

#[test]
fn unchanged_rule_results_are_scoped_to_the_selected_guarantees() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/ordered-notices/ordered_notices.model"
    );
    let invoke = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .args([
                "sensitivity",
                model,
                "--scenario",
                "TwoCarriers",
                "--rules",
                "rejectStale,secondCarrier",
                "--pairs",
                "--property",
                "FinalNoticeIsLatest",
            ])
            .args(flags)
            .output()
            .unwrap()
    };
    let full = invoke(&["--json"]);
    assert_eq!(full.status.code(), Some(0), "{full:?}");
    let mut full: Value = serde_json::from_slice(&full.stdout).unwrap();
    let comparisons = full["rule_removals"].as_array().unwrap();
    let schema =
        serde_json::to_value(model_workbench_protocol::sensitivity::rule_removals_schema())
            .unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    validator.validate(&full["rule_removals"]).unwrap();
    let mut malformed = full["rule_removals"].clone();
    malformed[0]["outcome"] = serde_json::json!("graphs_identical");
    assert!(!validator.is_valid(&malformed));
    assert!(
        comparisons
            .iter()
            .all(|result| result["outcome"] == "unchanged" && result["complete"] == true)
    );
    assert_eq!(comparisons[0]["scenarios"][0]["baseline_row"], 0);
    assert_eq!(comparisons[0]["scenarios"][0]["removal_row"], 1);

    let jointly = invoke(&["--json", "--property", "NeverShowOlder"]);
    assert_eq!(jointly.status.code(), Some(1), "{jointly:?}");
    let jointly: Value = serde_json::from_slice(&jointly.stdout).unwrap();
    let comparisons = jointly["rule_removals"].as_array().unwrap();
    assert_eq!(
        comparisons[0]["removed"],
        serde_json::json!(["rejectStale"])
    );
    assert_eq!(comparisons[0]["outcome"], "changed");
    assert_eq!(
        comparisons[0]["scenarios"][0]["measures"][0]["verdict"],
        "unchanged"
    );
    assert_eq!(
        comparisons[0]["scenarios"][0]["measures"][1]["verdict"],
        "changed"
    );
    assert_eq!(comparisons[2]["outcome"], "unchanged");

    let end: u64 = jointly["charged_work"].as_str().unwrap().parse().unwrap();
    let below = invoke(&[
        "--json",
        "--property",
        "NeverShowOlder",
        "--work-limit",
        &(end - 1).to_string(),
    ]);
    let below: Value = serde_json::from_slice(&below.stdout).unwrap();
    assert_eq!(below["rule_removals"][0], jointly["rule_removals"][0]);
    assert_eq!(below["rule_removals"][2]["outcome"], "unresolved");

    let legacy = invoke(&["--json-v1"]);
    let legacy: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    full["schema"] = serde_json::json!("model-workbench/rule-sensitivity/v1");
    full.as_object_mut().unwrap().remove("rule_removals");
    assert_eq!(legacy, full);
}

#[test]
fn unchanged_verdicts_can_have_different_trigger_observations() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("trigger.model");
    fs::write(
        &source,
        r"
model Conditional {
  const safeguard: Bool
  var ready: Bool
  init { ready }
  temporal ConditionalProgress = always(safeguard implies eventually(ready))
  scenario S { bind safeguard = true }
  check ConditionalProgress in S expect holds
}
",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("sensitivity")
        .arg(source)
        .args([
            "--scenario",
            "S",
            "--rules",
            "safeguard",
            "--property",
            "ConditionalProgress",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let comparison = &report["rule_removals"][0];
    assert_eq!(comparison["outcome"], "changed");
    assert_eq!(
        comparison["scenarios"][0]["measures"][0]["verdict"],
        "unchanged"
    );
    assert_eq!(
        comparison["scenarios"][0]["measures"][0]["trigger"],
        "changed"
    );
}
