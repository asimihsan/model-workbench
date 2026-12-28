#![cfg(feature = "report-schema")]

use std::{fs::OpenOptions, io::Write};

use model_workbench_protocol::quality::{
    manifest::Manifest,
    v3::{ActionActivity, QualityReport},
};
use schemars::{JsonSchema, generate::SchemaSettings};

fn export<T: JsonSchema>() {
    let path = std::env::var_os("MODEL_WORKBENCH_SCHEMA_OUT").expect("schema export path");
    let schema = SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<T>();
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap();
    file.write_all(&serde_json::to_vec_pretty(&schema).unwrap())
        .unwrap();
}

#[test]
#[ignore = "schema export via Mise"]
fn write_manifest_schema() {
    export::<Manifest>();
}

#[test]
#[ignore = "schema export via Mise"]
fn write_action_activity_schema() {
    export::<ActionActivity>();
}

#[test]
#[ignore = "schema export via Mise"]
fn write_quality_report_schema() {
    export::<QualityReport>();
}
