#![cfg(feature = "report-schema")]

use std::{io::Write, path::Path};

use model_workbench_protocol::{
    check::v2::{batch_schema, single_schema},
    quality::{
        manifest::Manifest,
        v3::{ActionActivity, QualityReport},
    },
    recording::{ExternalRecording, ObservationMapping, RecordingCheck},
};
use schemars::{JsonSchema, Schema, generate::SchemaSettings};

fn reference_schema<T: JsonSchema>() -> Schema {
    SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<T>()
}

fn export(schema: Schema, check_format: bool) {
    let path = std::env::var_os("MODEL_WORKBENCH_SCHEMA_OUT").expect("schema export path");
    let bytes = if check_format {
        // Check exports have historically sorted keys and ended with a newline.
        let mut bytes = serde_json::to_vec_pretty(&serde_json::to_value(&schema).unwrap()).unwrap();
        bytes.push(b'\n');
        bytes
    } else {
        serde_json::to_vec_pretty(&schema).unwrap()
    };
    let output = Path::new(&path);
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).unwrap();
    file.write_all(&bytes).unwrap();
    file.as_file().sync_all().unwrap();
    file.persist_noclobber(output).unwrap();
}

#[test]
#[ignore = "schema export via Mise"]
fn write_single_check_schema() {
    export(single_schema(), true);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_batch_check_schema() {
    export(batch_schema(), true);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_recording_schema() {
    export(reference_schema::<ExternalRecording>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_mapping_schema() {
    export(reference_schema::<ObservationMapping>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_recording_report_schema() {
    export(reference_schema::<RecordingCheck>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_manifest_schema() {
    export(reference_schema::<Manifest>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_action_activity_schema() {
    export(reference_schema::<ActionActivity>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_quality_report_schema() {
    export(reference_schema::<QualityReport>(), false);
}
