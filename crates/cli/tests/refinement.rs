use std::{fs, process::Command};

use model_workbench_protocol::refinement::{self, Report};
use serde_json::{Value, json};

#[test]
fn an_abstraction_can_match_every_step_and_still_lose_a_safety_fact() {
    let dir = tempfile::tempdir().unwrap();
    let concrete = dir.path().join("device.model");
    let abstraction = dir.path().join("short.model");
    let mapping = dir.path().join("mapping.json");
    fs::write(
        &concrete,
        include_str!("../../workbench/tests/fixtures/device_log.model"),
    )
    .unwrap();
    fs::write(
        &abstraction,
        include_str!("../../workbench/tests/fixtures/log_in_short.model"),
    )
    .unwrap();
    fs::write(
        &mapping,
        include_str!("../../workbench/tests/fixtures/log_refinement.json"),
    )
    .unwrap();
    let program = env!("CARGO_BIN_EXE_model-workbench");
    let executed = Command::new(program)
        .arg("refine")
        .arg(&concrete)
        .arg(&abstraction)
        .arg(&mapping)
        .args([
            "--scenario",
            "PositionFirst",
            "--property",
            "NothingSkipped",
            "--abstract-scenario",
            "Fair",
            "--abstract-property",
            "NeverAhead",
            "--work-limit",
            "100000000",
            "--json",
            "--evidence-dir",
        ])
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(
        executed.status.code(),
        Some(1),
        "{:?}",
        String::from_utf8_lossy(&executed.stderr)
    );
    let report: Value = serde_json::from_slice(&executed.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/refinement/v1");
    assert_eq!(report["transitions"]["count"], "0");
    assert_eq!(report["safety"]["count"], "37");

    let decoded = Report::decode(&executed.stdout).unwrap();
    assert!(decoded.rejects());
    assert_eq!(serde_json::to_value(decoded).unwrap(), report);
    let schema = serde_json::to_value(refinement::schema()).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    assert!(validator.is_valid(&report));
    for (pointer, replacement) in [
        ("/safety/first", Value::Null),
        ("/transitions/first", report["safety"]["first"].clone()),
    ] {
        let mut forged = report.clone();
        *forged.pointer_mut(pointer).unwrap() = replacement;
        assert!(!validator.is_valid(&forged), "accepted {pointer}");
        assert!(Report::decode(&serde_json::to_vec(&forged).unwrap()).is_err());
    }

    for (pointer, replacement) in [
        ("/safety/count", json!("999999")),
        ("/work_limit", json!("0")),
        ("/named_edges", json!("0")),
        ("/schema", json!({"model-workbench/refinement/v1": null})),
        ("/concrete/selection/scope", json!([])),
        ("/safety/first/steps", json!([["invented", [], []]])),
    ] {
        let mut forged = report.clone();
        *forged.pointer_mut(pointer).unwrap() = replacement;
        assert!(Report::decode(&serde_json::to_vec(&forged).unwrap()).is_err());
    }
    let evidence = dir.path().join("safety.refinement.json");
    let replay = || {
        Command::new(program)
            .arg("replay-refinement")
            .arg(&concrete)
            .arg(&abstraction)
            .arg(&evidence)
            .output()
            .unwrap()
    };
    let verified = replay();
    assert!(
        verified.status.success(),
        "{:?}",
        String::from_utf8_lossy(&verified.stderr)
    );
    assert!(
        String::from_utf8_lossy(&verified.stdout).contains("Verified Safety failure after 5 steps")
    );

    let mut contents: Value = serde_json::from_slice(&fs::read(&evidence).unwrap()).unwrap();
    contents["obligation"] = "transition".into();
    fs::write(&evidence, serde_json::to_vec(&contents).unwrap()).unwrap();
    assert_eq!(replay().status.code(), Some(2));
}

#[test]
fn mapping_reader_requires_object_rows_without_duplicate_fields() {
    let raw = include_bytes!("../../workbench/tests/fixtures/log_refinement.json");
    let mapping = refinement::MappingDocument::decode(raw).unwrap();
    let document: Value = serde_json::from_slice(raw).unwrap();
    assert_eq!(serde_json::to_value(mapping).unwrap(), document);
    let schema = serde_json::to_value(refinement::mapping_schema()).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    assert!(validator.is_valid(&document));

    let mut tagged = document.clone();
    tagged["schema"] = json!({"model-workbench/refinement-mapping/v1": null});
    assert!(refinement::MappingDocument::decode(&serde_json::to_vec(&tagged).unwrap()).is_err());

    let mut positional = document;
    let field = &mut positional["mapping"]["fields"][0];
    *field = json!([field["concrete"], field["abstract_field"]]);
    assert!(
        refinement::MappingDocument::decode(&serde_json::to_vec(&positional).unwrap()).is_err()
    );
    assert!(!validator.is_valid(&positional));

    let duplicated = br#"{"schema":"model-workbench/refinement-mapping/v1","mapping":{"fields":[],"fields":[],"actions":[]}}"#;
    assert!(refinement::MappingDocument::decode(duplicated).is_err());
}

#[cfg(unix)]
#[test]
fn replay_refinement_rejects_a_non_utf8_option() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args(["replay-refinement", "concrete", "abstract", "evidence"])
        .arg(OsString::from_vec(vec![0xff]))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unexpected argument"));
}
