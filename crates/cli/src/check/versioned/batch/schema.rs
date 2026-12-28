use std::{fs, path::Path};

use schemars::generate::SchemaSettings;
use serde::Serialize;
use serde_json::{Value, json};

use super::{Header, Request, Row, Totals, run};
use crate::files;

#[derive(Serialize, schemars::JsonSchema)]
#[schemars(extend(
    "if" = json!({"required": ["diagnostic"], "properties": {"diagnostic": {"type": "object"}}}),
    "then" = json!({"properties": {"rows": {"maxItems": 0}}}),
    "allOf" = [trace_request_matches_rows()]
))]
struct Envelope<'a> {
    #[serde(flatten)]
    header: Header<'a>,
    rows: Vec<Row<'a>>,
    totals: Totals,
}

fn trace_request_matches_rows() -> Value {
    json!({
        "if": {
            "required": ["request"],
            "properties": {"request": {
                "required": ["save_traces"],
                "properties": {"save_traces": {"const": true}}
            }}
        },
        "then": {"properties": {"rows": {"items": {"required": ["trace"]}}}},
        "else": {"properties": {"rows": {"items": {"not": {"required": ["trace"]}}}}}
    })
}

fn schema() -> Value {
    let schema = SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Envelope<'static>>();
    serde_json::to_value(schema).expect("serialize the batch schema")
}

#[test]
#[ignore = "writes the schema requested by the schemas:generate task"]
fn write_batch_check_schema() {
    let output = std::env::var_os("MODEL_WORKBENCH_SCHEMA_OUT").expect("schema output path");
    let schema = schema();
    jsonschema::draft202012::meta::validate(&schema).expect("valid Draft 2020-12 schema");
    let mut bytes = serde_json::to_vec_pretty(&schema).expect("encode schema");
    bytes.push(b'\n');
    files::publish(Path::new(&output), &bytes).expect("publish schema output");
}

#[test]
fn schema_accepts_streamed_rows_and_an_unstarted_batch() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("model.model");
    fs::write(
        &path,
        include_str!("../../../../../../examples/fair-lock/fair_lock.model"),
    )
    .unwrap();
    let command = || {
        let mut out = Vec::new();
        let status = run(
            &mut out,
            Request {
                json: true,
                model: path.clone(),
                solver: None,
                options: Default::default(),
                trace_dir: None,
            },
        );
        let report: Value = serde_json::from_slice(&out).unwrap();
        (status, report)
    };

    let schema = schema();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let (status, checked) = command();
    assert_eq!(status.unwrap(), 1);
    validator.validate(&checked).unwrap();

    fs::write(&path, "invalid model").unwrap();
    let (status, mut error) = command();
    assert!(status.is_err());
    validator.validate(&error).unwrap();
    error["rows"] = checked["rows"].clone();
    assert!(
        !validator.is_valid(&error),
        "an unstarted batch cannot contain checked rows"
    );
}

#[test]
fn schema_keeps_batch_trace_receipts_bound_to_requested_witnesses() {
    let directory = tempfile::tempdir().unwrap();
    let model =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/fair-lock/fair_lock.model");
    let mut output = Vec::new();
    assert_eq!(
        run(
            &mut output,
            Request {
                json: true,
                model,
                solver: None,
                options: Default::default(),
                trace_dir: Some(directory.path().join("traces")),
            },
        )
        .unwrap(),
        1
    );
    let report: Value = serde_json::from_slice(&output).unwrap();
    let validator = jsonschema::draft202012::new(&schema()).unwrap();
    validator.validate(&report).unwrap();
    let mut wrong = report.clone();
    wrong["request"]
        .as_object_mut()
        .unwrap()
        .remove("save_traces");
    assert!(!validator.is_valid(&wrong));
    let mut wrong = report.clone();
    wrong["rows"][0].as_object_mut().unwrap().remove("trace");
    assert!(!validator.is_valid(&wrong));
    let mut hidden = report.clone();
    let row = hidden["rows"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["trace"]["status"] == "saved")
        .unwrap();
    row["trace"] = json!({"status": "unavailable"});
    assert!(!validator.is_valid(&hidden));
    let mut wrong = report;
    let row = wrong["rows"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["result"]["verdict"] == "holds")
        .unwrap();
    row["trace"] = json!({"status": "saved", "sha256": "a".repeat(64)});
    assert!(!validator.is_valid(&wrong));
}
