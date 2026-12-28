use std::{fs, path::Path};

use schemars::generate::SchemaSettings;
use serde::Serialize;
use serde_json::{Value, json};

use super::{Header, Request, Row, Totals, run};
use crate::files;

#[derive(Serialize, schemars::JsonSchema)]
#[schemars(extend(
    "if" = json!({"required": ["diagnostic"], "properties": {"diagnostic": {"type": "object"}}}),
    "then" = json!({"properties": {"rows": {"maxItems": 0}}})
))]
struct Envelope<'a> {
    #[serde(flatten)]
    header: Header<'a>,
    rows: Vec<Row<'a>>,
    totals: Totals,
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
                model: path.clone(),
                solver: None,
                options: Default::default(),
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
