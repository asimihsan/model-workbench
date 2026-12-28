use std::{fs, process::Command};

use serde_json::{Value, json};

const SOURCE: &str = include_str!("../../../examples/ordered-notices/ordered_notices.model");

#[test]
fn sensitivity_and_compare_accept_authored_transition_guarantees() {
    let temporary = tempfile::tempdir().unwrap();
    let model = temporary.path().join("notices.model");
    fs::write(&model, SOURCE).unwrap();
    let binary = env!("CARGO_BIN_EXE_model-workbench");

    let matrix = Command::new(binary)
        .arg("sensitivity")
        .arg(&model)
        .args([
            "--scenario",
            "TwoCarriers",
            "--property",
            "NeverShowOlder",
            "--rules",
            "rejectStale,secondCarrier",
            "--pairs",
            "--json",
            "--trace-dir",
        ])
        .arg(temporary.path())
        .output()
        .unwrap();
    assert_eq!(matrix.status.code(), Some(1), "{matrix:?}");
    let report: Value = serde_json::from_slice(&matrix.stdout).unwrap();
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    let unguarded = rows
        .iter()
        .find(|row| row["identity"]["removed"] == json!(["rejectStale"]))
        .unwrap();
    let result = &unguarded["cells"][0];
    assert_eq!(result["status"], "violation");
    let evidence = &result["evidence"];
    assert_eq!(evidence["status"], "verified");
    let replay = Command::new(binary)
        .arg("replay")
        .arg(
            temporary
                .path()
                .join(evidence["model_file"].as_str().unwrap()),
        )
        .arg(
            temporary
                .path()
                .join(evidence["trace_file"].as_str().unwrap()),
        )
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");

    let compare = Command::new(binary)
        .arg("compare")
        .arg(&model)
        .args([
            "--property",
            "NeverShowOlder",
            "--scenario",
            "TwoCarriers",
            "--scenario",
            "Unguarded",
        ])
        .output()
        .unwrap();
    assert!(compare.status.success(), "{compare:?}");
    let stdout = String::from_utf8(compare.stdout).unwrap();
    assert!(stdout.contains(r#"scenario="TwoCarriers" verdict=holds"#));
    assert!(stdout.contains(r#"scenario="Unguarded" verdict=violation"#));
}
