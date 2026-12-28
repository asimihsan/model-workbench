use std::{fs, path::Path};

use schemars::generate::SchemaSettings;
use serde_json::{Value, json};

use super::{Report, Request, run};
use crate::files;

fn schema() -> Value {
    let schema = SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Report<'static>>();
    serde_json::to_value(schema).expect("serialize the check schema")
}

#[test]
#[ignore = "writes the schema requested by the schemas:generate task"]
fn write_single_check_schema() {
    let output = std::env::var_os("MODEL_WORKBENCH_SCHEMA_OUT").expect("schema output path");
    let schema = schema();
    jsonschema::draft202012::meta::validate(&schema).expect("valid Draft 2020-12 schema");
    let mut bytes = serde_json::to_vec_pretty(&schema).expect("encode schema");
    bytes.push(b'\n');
    files::publish(Path::new(&output), &bytes).expect("publish schema output");
}

#[test]
fn schema_distinguishes_a_check_result_from_an_input_diagnostic() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.model");
    fs::write(
        &path,
        "model Flags {
        const flag: Bool
        fact Legal = flag
        invariant Valid = flag
        scenario S {}
        check Valid in S expect holds
    }",
    )
    .unwrap();
    let command = |scenario: &str| {
        let request = Request {
            model: path.clone(),
            scenario: scenario.into(),
            property: "Valid".into(),
            solver: None,
            options: Default::default(),
        };
        let mut out = Vec::new();
        let status = run(&mut out, request);
        let report: Value = serde_json::from_slice(&out).unwrap();
        (status, report)
    };
    let schema = schema();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();

    let (status, checked) = command("S");
    assert_eq!(status.unwrap(), 0);
    validator.validate(&checked).unwrap();

    let (status, error) = command("Missing");
    assert!(status.is_err());
    validator.validate(&error).unwrap();

    let mut invalid = checked.clone();
    invalid["status"] = json!("error");
    assert!(!validator.is_valid(&invalid));
    let mut invalid = error.clone();
    invalid["status"] = json!("checked");
    assert!(!validator.is_valid(&invalid));

    let mut mixed = checked.clone();
    mixed["diagnostic"] = error["diagnostic"].clone();
    assert!(!validator.is_valid(&mixed));
    mixed["status"] = json!("error");
    assert!(!validator.is_valid(&mixed));
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn schema_accepts_the_checked_owned_result_and_requires_its_proof_phase() {
    let request = Request {
        model: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/structural-proof/publishing.model"),
        scenario: "S".into(),
        property: "Valid".into(),
        solver: Some(model_workbench::SolverMode::Auto),
        options: Default::default(),
    };
    let mut out = Vec::new();
    assert_eq!(run(&mut out, request).unwrap(), 0);
    let mut report: Value = serde_json::from_slice(&out).unwrap();
    let validator = jsonschema::draft202012::new(&schema()).unwrap();
    validator.validate(&report).unwrap();
    let basis = &mut report["result"]["evidence"]["basis"];
    assert_eq!(basis["kind"], "checked_contradiction");
    assert_eq!(basis["phase"], "target");
    basis["phase"] = json!("unknown");
    assert!(!validator.is_valid(&report));
}
