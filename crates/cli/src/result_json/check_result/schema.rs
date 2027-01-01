use std::{ffi::OsString, path::Path};

use clap::Parser;
use schemars::generate::SchemaSettings;
use serde_json::{Value, json};

use super::CheckResult;
use crate::{args, check, files};

fn schema() -> Value {
    let schema = SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<CheckResult<'static>>();
    serde_json::to_value(schema).unwrap()
}

fn schema_bytes(schema: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(schema).expect("encode schema");
    bytes.push(b'\n');
    bytes
}

#[test]
#[ignore = "writes the schema requested by the schemas:generate task"]
fn write_legacy_result_schema() {
    let output = std::env::var_os("MODEL_WORKBENCH_SCHEMA_OUT").expect("schema output path");
    let schema = schema();
    jsonschema::draft202012::meta::validate(&schema).expect("valid Draft 2020-12 schema");
    files::publish(Path::new(&output), &schema_bytes(&schema)).expect("publish schema output");
}

fn command_report(model: &Path, args: &[&str], status: u8) -> Value {
    let command = [OsString::from("check"), model.as_os_str().to_owned()]
        .into_iter()
        .chain(args.iter().copied().map(OsString::from));
    let mut out = Vec::new();
    let arguments = args::check::Arguments::try_parse_from(command).unwrap();
    let exit = match args::Command::try_from(arguments).unwrap() {
        args::Command::Check(request) => check::run(&mut out, request),
        args::Command::CheckAll(request) => check::run_batch(&mut out, request),
        _ => panic!("expected a check command"),
    };
    assert_eq!(exit.unwrap(), status);
    serde_json::from_slice(&out).unwrap()
}

#[test]
fn legacy_result_schema_accepts_command_output_and_rejects_contract_drift() {
    let schema = schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema_bytes(&schema), schema_bytes(&self::schema()));
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();

    let model =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/fair-lock/fair_lock.model");
    let batch = command_report(&model, &["--all", "--json-v1"], 1);
    let rows = batch["rows"].as_array().unwrap();
    assert!(rows.iter().any(|row| {
        row["query"]["scenario"] == "Weak"
            && row["query"]["property"] == "NoStarvation"
            && row["result"]["verdict"] == "violation"
    }));
    let round_trip = |value: &Value| {
        let report: CheckResult<'static> = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(report).unwrap(), *value);
    };
    for row in rows {
        round_trip(&row["result"]);
        for key in ["expectation", "judgement", "instance", "progress"] {
            let mut missing = row["result"].clone();
            assert!(missing.as_object_mut().unwrap().remove(key).is_some());
            assert!(!validator.is_valid(&missing));
            assert!(
                serde_json::from_value::<CheckResult<'static>>(missing).is_err(),
                "missing {key}"
            );
        }
        validator
            .validate(&row["result"])
            .unwrap_or_else(|error| panic!("{error}: {row}"));
    }
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/two-phase-commit/two_phase_commit.model");
    let complete = command_report(
        &model,
        &[
            "--scenario",
            "Safe",
            "--property",
            "Consistent",
            "--json-v1",
        ],
        0,
    );
    let work: u64 = complete["result"]["stats"]["work"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let single = command_report(
        &model,
        &[
            "--scenario",
            "Safe",
            "--property",
            "Consistent",
            "--json-v1",
            "--work-limit",
            &(work / 2).to_string(),
            "--progress",
        ],
        3,
    );
    let actual = &single["result"];
    assert_eq!(actual["verdict"], "cutoff");
    assert_eq!(actual["progress"]["kind"], "invariant_cutoff");
    validator.validate(actual).unwrap();
    round_trip(actual);

    let mut invalid = actual.clone();
    invalid.as_object_mut().unwrap().remove("verdict");
    assert!(!validator.is_valid(&invalid), "a verdict is required");
    invalid = actual.clone();
    invalid["verdict"] = json!("unknown");
    assert!(
        !validator.is_valid(&invalid),
        "the verdict vocabulary is closed"
    );
    invalid = actual.clone();
    for (value, accepted) in [
        ("0", true),
        ("00", false),
        ("9007199254740993", true),
        ("18446744073709551615", true),
        ("18446744073709551616", false),
        ("99999999999999999999", false),
        ("-1", false),
        ("1.0", false),
        ("1\n", false),
    ] {
        invalid["stats"]["work"] = json!(value);
        assert_eq!(
            serde_json::from_value::<CheckResult<'static>>(invalid.clone()).is_ok(),
            accepted
        );
        assert_eq!(
            validator.is_valid(&invalid),
            accepted,
            "work count {value:?}"
        );
    }
    invalid["stats"]["work"] = json!(9_007_199_254_740_993_u64);
    assert!(
        !validator.is_valid(&invalid),
        "work uses lossless decimal strings"
    );
    let maximum = u64::MAX.to_string().into_bytes();
    for index in 0..maximum.len() {
        for digit in b'0'..=b'9' {
            let mut digits = maximum.clone();
            digits[index] = digit;
            let text = String::from_utf8(digits).unwrap();
            let accepted = text
                .parse::<u64>()
                .is_ok_and(|value| value.to_string() == text);
            invalid["stats"]["work"] = json!(text);
            assert_eq!(
                validator.is_valid(&invalid),
                accepted,
                "work count {text:?}"
            );
        }
    }
    invalid = actual.clone();
    invalid["progress"]["kind"] = json!("unknown");
    assert!(
        !validator.is_valid(&invalid),
        "the progress vocabulary is closed"
    );
}
