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
    assert_eq!(report["schema"], "model-workbench/rule-sensitivity/v1");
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
