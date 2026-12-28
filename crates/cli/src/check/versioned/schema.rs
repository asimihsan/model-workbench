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
            proof_out: None,
            trace: None,
            instance_out: None,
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

    let mut fabricated_witness = checked.clone();
    fabricated_witness["trace"] = json!({"status": "saved", "sha256": "a".repeat(64)});
    assert!(!validator.is_valid(&fabricated_witness));

    let mut fabricated_configuration = checked.clone();
    fabricated_configuration["result"]["instance"] = Value::Null;
    fabricated_configuration["configuration"] =
        json!({"status": "saved", "sha256": "a".repeat(64)});
    assert!(!validator.is_valid(&fabricated_configuration));

    let mut mixed = checked.clone();
    mixed["diagnostic"] = error["diagnostic"].clone();
    assert!(!validator.is_valid(&mixed));
    mixed["status"] = json!("error");
    assert!(!validator.is_valid(&mixed));

    let mut exhaustive = checked;
    exhaustive["proof"] = json!({"status": "saved", "phase": "target", "sha256": "a".repeat(64)});
    assert!(!validator.is_valid(&exhaustive));
}

#[test]
fn schema_ties_trace_publication_to_a_checked_witness() {
    let temporary = tempfile::tempdir().unwrap();
    let trace = temporary.path().join("trace.json");
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/rack-failover/rack_failover.model");
    let validator = jsonschema::draft202012::new(&schema()).unwrap();
    let check = |expected_status| {
        let mut out = Vec::new();
        let status = run(
            &mut out,
            Request {
                model: model.clone(),
                scenario: "permissive".into(),
                property: "Available".into(),
                solver: None,
                options: Default::default(),
                proof_out: None,
                trace: Some(trace.clone()),
                instance_out: None,
            },
        );
        assert_eq!(status.unwrap(), expected_status);
        let report: Value = serde_json::from_slice(&out).unwrap();
        validator.validate(&report).unwrap();
        report
    };
    let saved = check(1);
    assert_eq!(saved["trace"]["status"], "saved");
    let collision = check(2);
    assert_eq!(collision["trace"]["status"], "failed");
    let mut wrong_digest = saved.clone();
    wrong_digest["trace"]["sha256"] = json!("invalid digest");
    assert!(!validator.is_valid(&wrong_digest));
    let mut wrong_verdict = saved;
    wrong_verdict["result"]["verdict"] = json!("cutoff");
    assert!(!validator.is_valid(&wrong_verdict));
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn schema_accepts_the_checked_owned_result_and_requires_its_proof_phase() {
    let directory = tempfile::tempdir().unwrap();
    let proof_path = directory.path().join("target.proof.json");
    let configuration = directory.path().join("facts.json");
    let request = Request {
        model: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/structural-proof/publishing.model"),
        scenario: "S".into(),
        property: "Valid".into(),
        solver: Some(model_workbench::SolverMode::Auto),
        options: Default::default(),
        proof_out: Some(proof_path.clone()),
        trace: None,
        instance_out: Some(configuration.clone()),
    };
    let mut out = Vec::new();
    assert_eq!(run(&mut out, request).unwrap(), 0);
    let mut report: Value = serde_json::from_slice(&out).unwrap();
    let validator = jsonschema::draft202012::new(&schema()).unwrap();
    validator.validate(&report).unwrap();
    assert!(proof_path.exists());
    assert!(configuration.exists());
    assert_eq!(report["configuration"]["status"], "saved");
    assert_eq!(report["proof"]["status"], "saved");
    for invalid_verdict in ["no_admissible_configuration", "unsupported"] {
        let mut contradictory = report.clone();
        contradictory.as_object_mut().unwrap().remove("proof");
        contradictory["result"]["verdict"] = json!(invalid_verdict);
        assert!(!validator.is_valid(&contradictory));
    }
    let mut malformed = report.clone();
    malformed["proof"].as_object_mut().unwrap().remove("sha256");
    assert!(!validator.is_valid(&malformed));

    let mut wrong_phase = report.clone();
    wrong_phase["proof"]["phase"] = json!("facts");
    assert!(!validator.is_valid(&wrong_phase));

    let mut missing_result = report.clone();
    missing_result.as_object_mut().unwrap().remove("result");
    missing_result["status"] = json!("error");
    missing_result["diagnostic"] =
        json!({"kind": "input", "message": "unknown query", "span": null});
    assert!(!validator.is_valid(&missing_result));

    let mut unverified = report.clone();
    unverified["result"]["evidence"]["basis"]["kind"] = json!("reported_contradiction");
    assert!(!validator.is_valid(&unverified));

    let mut failed = report.clone();
    failed["proof"] = json!({
        "status": "failed",
        "phase": "target",
        "diagnostic": {"kind": "input", "message": "destination exists", "span": null},
    });
    validator.validate(&failed).unwrap();
    failed["proof"]["phase"] = json!("facts");
    assert!(!validator.is_valid(&failed));

    let basis = &mut report["result"]["evidence"]["basis"];
    assert_eq!(basis["kind"], "checked_contradiction");
    assert_eq!(basis["phase"], "target");
    basis["phase"] = json!("unknown");
    assert!(!validator.is_valid(&report));
}
