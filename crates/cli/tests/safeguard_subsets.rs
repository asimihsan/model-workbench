use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;

const MODEL: &str = r"
model Admission {
  const verifyReceipt: Bool
  const verifyEpoch: Bool
  const verifyIdentity: Bool
  const traffic: Bool
  var admittedInvalid: Bool
  init { not admittedInvalid }
  action accept() when traffic and not admittedInvalid and
    not (verifyReceipt or (verifyEpoch and verifyIdentity)) {
    admittedInvalid := true
  }
  invariant Activated = false
  invariant Admissible = not admittedInvalid
  invariant Consistent = true
  scenario Active {
    bind verifyReceipt = true
    bind verifyEpoch = true
    bind verifyIdentity = true
    bind traffic = true
  }
  scenario Quiet extends Active { bind traffic = false }
}";

fn subsets(path: &Path, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("sensitivity")
        .arg(path)
        .args([
            "--scenario",
            "Quiet",
            "--scenario",
            "Active",
            "--rules",
            "verifyReceipt,verifyEpoch,verifyIdentity",
            "--property",
            "Consistent",
            "--property",
            "Admissible",
            "--subsets",
        ])
        .args(flags)
        .output()
        .unwrap()
}

#[test]
fn subset_schema_accepts_complete_and_unresolved_cli_reports() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("admission.model");
    fs::write(&path, MODEL).unwrap();
    let schema = serde_json::to_value(model_workbench_protocol::rule_subsets::schema()).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();

    for (limit, exit) in [("1000000", 1), ("0", 3)] {
        let output = subsets(&path, &["--work-limit", limit, "--json"]);
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let summary = &report["subsets"];
        validator.validate(summary).unwrap();

        let mut bad_outcome = summary.clone();
        bad_outcome["policies"][0]["outcome"] = "holds".into();
        assert!(!validator.is_valid(&bad_outcome));

        let mut missing_count = summary.clone();
        missing_count["policies"][0]
            .as_object_mut()
            .unwrap()
            .remove("completed_cells");
        assert!(!validator.is_valid(&missing_count));

        let mut invalid_failure = summary.clone();
        invalid_failure["policies"][0]["verified_failure"] =
            serde_json::json!({"row": -1, "cell": 0});
        assert!(!validator.is_valid(&invalid_failure));
    }
}

#[test]
fn proves_minimal_alternatives_and_replays_each_maximal_failure() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("admission.model");
    fs::write(&path, MODEL).unwrap();

    let worker_flags = [
        "--work-limit",
        "1000000",
        "--cell-work-limit",
        "10000",
        "--activation-invariant",
        "Activated",
        "--json",
    ];
    let serial = subsets(&path, &worker_flags);
    let output = subsets(
        &path,
        &[
            "--jobs",
            "4",
            "--work-limit",
            "1000000",
            "--cell-work-limit",
            "10000",
            "--trace-dir",
            root.path().to_str().unwrap(),
            "--activation-invariant",
            "Activated",
            "--json",
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/rule-sensitivity/v3");
    let summary = &report["subsets"];
    assert_eq!(summary["scenarios"], serde_json::json!(["Active", "Quiet"]));
    assert_eq!(
        summary["properties"],
        serde_json::json!(["Admissible", "Consistent"])
    );
    assert_eq!(
        summary["rules"],
        serde_json::json!(["verifyEpoch", "verifyIdentity", "verifyReceipt"])
    );
    assert_eq!(output.status, serial.status, "{serial:?}");
    let serial: Value = serde_json::from_slice(&serial.stdout).unwrap();
    assert_eq!(report["subsets"], serial["subsets"]);
    assert_eq!(report["charged_work"], serial["charged_work"]);
    let rows = report["rows"].as_array().unwrap();
    let policies = summary["policies"].as_array().unwrap();
    assert_eq!((rows.len(), policies.len()), (16, 8));
    for (index, policy) in policies.iter().enumerate() {
        assert_eq!(policy["rows"], serde_json::json!([index, index + 8]));
        assert_eq!(policy["completed_cells"], 4);
        assert_eq!(policy["expected_cells"], 4);
        let enabled = policy["enabled"].as_array().unwrap();
        let has = |name: &str| enabled.iter().any(|rule| rule == name);
        let sufficient = has("verifyReceipt") || (has("verifyEpoch") && has("verifyIdentity"));
        let minimal =
            sufficient && (enabled.len() == 1 || enabled.len() == 2 && !has("verifyReceipt"));
        let maximal = !sufficient && enabled.len() == 1;
        assert_eq!(
            policy["outcome"],
            if sufficient { "sufficient" } else { "failing" }
        );
        assert_eq!(policy["minimal_sufficient"], minimal);
        assert_eq!(policy["maximal_failing"], maximal);
        assert!(
            rows[index + 8]["cells"]
                .as_array()
                .unwrap()
                .iter()
                .skip(1)
                .all(|cell| cell["status"] == "holds")
        );
        assert_eq!(rows[index]["cells"][0]["fault_activation"], "exercised");
        assert_eq!(rows[index + 8]["cells"][0]["fault_activation"], "exercised");
        if maximal {
            assert_eq!(
                policy["verified_failure"],
                serde_json::json!({"row": index, "cell": 1})
            );
            let failure = &rows[index]["cells"][1];
            assert_eq!(failure["property"], "Admissible");
            let evidence = &failure["evidence"];
            let read_trace = |cell: &Value| -> Value {
                let path = root
                    .path()
                    .join(cell["evidence"]["trace_file"].as_str().unwrap());
                serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
            };
            let trace = read_trace(failure);
            assert_eq!(trace["payload"]["property"], "Admissible");
            assert_eq!(
                trace["payload"]["scenario"],
                rows[index]["identity"]["derived_scenario"]
            );
            let activation = read_trace(&rows[index]["cells"][0]);
            assert_eq!(activation["payload"]["property"], "Activated");
            assert_ne!(activation["sha256"], trace["sha256"]);
            let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("replay")
                .arg(root.path().join(evidence["model_file"].as_str().unwrap()))
                .arg(root.path().join(evidence["trace_file"].as_str().unwrap()))
                .output()
                .unwrap();
            assert!(replay.status.success(), "{replay:?}");
            assert!(String::from_utf8_lossy(&replay.stdout).contains("verdict=valid-replay"));
        }
    }
}

#[test]
fn unfinished_and_invalid_modes_do_not_claim_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("admission.model");
    fs::write(&path, MODEL).unwrap();

    let partial = subsets(&path, &["--work-limit", "0", "--json"]);
    assert_eq!(partial.status.code(), Some(3), "{partial:?}");
    let report: Value = serde_json::from_slice(&partial.stdout).unwrap();
    let policies = report["subsets"]["policies"].as_array().unwrap();
    assert_eq!(policies.len(), 8);
    for policy in policies {
        assert_eq!(policy["outcome"], "unresolved");
        assert_eq!(policy["minimal_sufficient"], false);
        assert_eq!(policy["maximal_failing"], false);
        assert_eq!(policy["completed_cells"], 0);
        assert!(policy["verified_failure"].is_null());
    }

    for incompatible in ["--pairs", "--json-v1"] {
        let output = subsets(&path, &[incompatible]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("--subsets requires --rules"));
    }
}

#[test]
fn rejects_oversized_products_before_deriving_settings() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("admission.model");
    fs::write(&path, MODEL).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("sensitivity")
        .arg(&path)
        .args([
            "--scenario",
            "Active",
            "--scenario",
            "Quiet",
            "--property",
            "Admissible",
            "--subsets",
            "--rules",
            "One,Two,Three,Four,Five,Six,Seven,Eight,Nine",
            "--work-limit",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("at most 512 cells"));
}
