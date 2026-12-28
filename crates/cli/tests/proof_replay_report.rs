use std::{fs, path::Path, process::Command};

use model_workbench_protocol::proof_replay::{Report, Status, schema};
use serde_json::Value;
#[cfg(feature = "owned-structural-solver")]
use serde_json::json;

const MODEL: &str = r#"
model Publishing {
    const allowed: Bool
    fact Legal = allowed
    invariant Valid = allowed
    scenario S {}
    check Valid in S
}
"#;

fn replay(model: &Path, proof: &Path, work: &str, phase: &str, exit: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay-proof")
        .arg(model)
        .arg(proof)
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--phase",
            phase,
            "--work-limit",
            work,
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    let report = serde_json::from_slice(&output.stdout).unwrap();
    let checked = Report::decode(&output.stdout).unwrap();
    assert_eq!(
        checked.status,
        if exit == 0 {
            Status::Verified
        } else {
            Status::Unverified
        }
    );
    assert_schema(&report, true);
    report
}

fn assert_schema(value: &Value, valid: bool) {
    let schema = serde_json::to_value(schema()).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert_eq!(validator.is_valid(value), valid, "{value}");
}

#[test]
fn unavailable_proof_keeps_the_v1_error_receipt() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("publishing.model");
    let proof = directory.path().join("missing.json");
    fs::write(&model, MODEL).unwrap();
    let row = replay(&model, &proof, "5000000", "target", 2);
    assert_eq!(row["schema"], "model-workbench/structural-proof-replay/v1");
    assert_eq!(row["status"], "unverified");
    assert_eq!(row["work"], Value::Null);
    assert_eq!(row["proof_sha256"], Value::Null);
    if cfg!(feature = "owned-structural-solver") {
        assert_eq!(row["diagnostic"]["kind"], "input");
        assert!(row["source_sha256"].is_string());
    } else {
        assert_eq!(row["diagnostic"]["kind"], "unsupported");
        assert_eq!(row["source_sha256"], Value::Null);
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn proof_receipt_requires_evidence_and_preserves_cutoff_and_phase_errors() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("publishing.model");
    let proof = directory.path().join("proof.json");
    fs::write(&model, MODEL).unwrap();
    let checked = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--solver",
            "owned",
            "--proof-out",
        ])
        .arg(&proof)
        .arg("--json")
        .output()
        .unwrap();
    assert!(checked.status.success(), "{checked:?}");
    let report = replay(&model, &proof, "5000000", "target", 0);

    let text = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay-proof")
        .arg(&model)
        .arg(&proof)
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--phase",
            "target",
        ])
        .output()
        .unwrap();
    assert!(text.status.success(), "{text:?}");
    assert_eq!(
        text.stdout,
        b"verified Boolean contradiction for \"target\" phase\n"
    );
    let cut = replay(&model, &proof, "0", "target", 3);
    assert_eq!(cut["diagnostic"]["kind"], "cutoff");
    let wrong = replay(&model, &proof, "5000000", "facts", 2);
    assert_eq!(wrong["phase"], "facts");

    for (field, value) in [
        ("work", Value::Null),
        ("work", json!("0")),
        ("source_sha256", Value::Null),
        ("proof_sha256", Value::Null),
        (
            "diagnostic",
            json!({"kind": "input", "message": "unexpected", "span": null}),
        ),
    ] {
        let mut forged = report.clone();
        forged[field] = value;
        assert_schema(&forged, false);
        assert!(Report::decode(&serde_json::to_vec(&forged).unwrap()).is_err());
    }
    let mut over_budget = report;
    over_budget["work"] = json!("5000001");
    assert!(Report::decode(&serde_json::to_vec(&over_budget).unwrap()).is_err());
}
