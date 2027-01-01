use std::{fs, process::Command};

use serde_json::{Value, json};

#[test]
fn bundling_matches_the_wire_engine_and_supports_normal_checks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("releases.json");
    let source = include_str!("../../../examples/rollback/releases.bundle.json");
    fs::write(&path, source).unwrap();
    let bundle: Value = serde_json::from_str(source).unwrap();
    let binary = env!("CARGO_BIN_EXE_model-workbench");
    // Independently computed SHA-256 of the canonical dependency records.
    for (entry, property, digest) in [
        (
            "deployment",
            "StaysAtV1",
            "9f9bf28e71ac4bf990f26851bae5cc8eba4f7768ecc9a2832340a7e5715af9a9",
        ),
        (
            "rollback",
            "StaysAtV2",
            "b5c399b65e8d621124b14efd75653e2254f9f77cd159ca7e9faedf2c015e345b",
        ),
    ] {
        let compiled = Command::new(binary)
            .arg("bundle")
            .arg(&path)
            .arg(entry)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        assert!(
            compiled
                .stdout
                .starts_with(format!("// model-workbench bundle v1 {digest}\n").as_bytes())
        );
        let model_text = std::str::from_utf8(&compiled.stdout).unwrap();
        let mut session = model_workbench::wire::Session::default();
        let describe = json!({
            "operation":"describe", "source":model_text, "include_fairness_groups":true
        });
        session.execute_json(&describe.to_string());
        assert!(session.presentation_sha256().is_some());

        let request = json!({"operation": "resolve_bundle", "bundle": bundle, "entry": entry});
        let wire = session.execute_json(&request.to_string());
        assert_eq!(
            wire,
            json!({"ok":true,"report":{"kind":"resolved_bundle","source":model_text}}).to_string()
        );
        assert!(session.presentation_sha256().is_none());
        let model = dir.path().join(format!("{entry}.model"));
        fs::write(&model, compiled.stdout).unwrap();
        let verified = Command::new(binary)
            .arg("check")
            .arg(&model)
            .args(["--scenario", "Small", "--property", property])
            .output()
            .unwrap();
        assert_eq!(
            verified.status.code(),
            Some(1),
            "{}",
            String::from_utf8_lossy(&verified.stderr)
        );
    }
}

#[test]
fn bundle_records_reject_positional_arrays_in_both_transports() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("releases.json");
    let record = json!({"id": "entry", "source": "model M {}", "requires": []});
    let positional = json!(["entry", "model M {}", []]);
    for invalid in [
        json!(["model-workbench/source-bundle/v1", [record]]),
        json!({"schema": "model-workbench/source-bundle/v1", "sources": [positional]}),
    ] {
        fs::write(&path, invalid.to_string()).unwrap();
        let run = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("bundle")
            .arg(&path)
            .arg("entry")
            .output()
            .unwrap();
        assert_eq!(run.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&run.stderr).contains("must use JSON records"));

        let request = json!({"operation": "resolve_bundle", "bundle": invalid, "entry": "entry"});
        let wire: Value =
            serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string()))
                .unwrap();
        assert_eq!(wire["error"]["kind"], "input");
        assert!(
            wire["error"]["message"]
                .as_str()
                .unwrap()
                .contains("must use JSON records")
        );
    }
}
