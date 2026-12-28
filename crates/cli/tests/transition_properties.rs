use std::{fs, process::Command};

use serde_json::Value;

#[test]
fn action_invariants_use_the_ordinary_batch_and_strict_replay_commands() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("position.model");
    fs::write(
        &model,
        include_str!("../../workbench/tests/fixtures/step_property.model"),
    )
    .unwrap();
    let binary = env!("CARGO_BIN_EXE_model-workbench");
    let output = Command::new(binary)
        .arg("check")
        .arg(&model)
        .args(["--all", "--json", "--trace-dir"])
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows[0]["query"]["kind"], "transition_invariant");
    assert_eq!(rows[0]["result"]["verdict"], "holds");
    assert_eq!(rows[1]["result"]["verdict"], "violation");
    assert_eq!(rows[1]["result"]["judgement"], "met");
    assert_eq!(rows[1]["trace"]["status"], "saved");
    let artifact = "Broken-NeverBack.trace.json";
    let replayed = Command::new(binary)
        .arg("replay")
        .arg(model)
        .arg(directory.path().join(artifact))
        .output()
        .unwrap();
    assert!(
        replayed.status.success(),
        "{:?}",
        String::from_utf8_lossy(&replayed.stderr)
    );
}
