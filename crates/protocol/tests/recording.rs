use model_workbench_protocol::recording::{
    DecodeError, EXPECTED_OBSERVATION_LIMIT, RECORDING_BYTE_LIMIT, RECORDING_STEP_LIMIT,
    RecordingOutcome, decode_mapping, decode_recording, decode_recording_check,
};
use serde_json::{Value, json};

const RECORDING: &[u8] = br#"{
    "schema":"model-workbench/recording/v1",
    "source_sha256":"source",
    "scenario":"Safe",
    "property":"AtMostOnce",
    "instance":{"scope":{},"bindings":[]},
    "implementation_revision":"impl-v1",
    "mapping_revision":"mapping-v1",
    "mapping_sha256":"mapping",
    "initial":[{"name":"count","value":{"kind":"nat","value":0}}],
    "steps":[],
    "completion":"complete"
}"#;

const MAPPING: &[u8] = br#"{
    "schema":"model-workbench/observation-mapping/v1",
    "revision":"mapping-v1",
    "fields":[{"field":"count","required":true}],
    "commands":[]
}"#;

fn report() -> Value {
    let mut doc: Value = serde_json::from_slice(RECORDING).unwrap();
    let fields = doc["initial"].clone();
    let root = doc.as_object_mut().unwrap();
    root.remove("initial");
    root.remove("steps");
    root.insert("schema".into(), json!("model-workbench/recording-check/v1"));
    root.insert("recording_sha256".into(), json!("recording"));
    root.insert("work".into(), json!("9007199254740993"));
    root.insert("work_limit".into(), json!("18446744073709551615"));
    root.insert(
        "result".into(),
        json!({"status":"matched","steps":0,"path":{"initial":fields,"steps":[]}}),
    );
    doc
}

#[test]
fn historical_objects_and_wide_work_counts_round_trip() {
    let mapping = decode_mapping(MAPPING).unwrap();
    assert_eq!(mapping.fields[0].field, "count");
    let recording = decode_recording(RECORDING).unwrap();
    assert_eq!(recording.initial.unwrap()[0].value.to_string(), "0");

    let value = report();
    let decoded = decode_recording_check(value.to_string().as_bytes()).unwrap();
    assert_eq!(decoded.work.0, (1 << 53) + 1);
    assert_eq!(decoded.work_limit.0, u64::MAX);
    assert!(matches!(
        decoded.result,
        RecordingOutcome::Matched { steps: 0, .. }
    ));
    assert_eq!(serde_json::to_value(decoded).unwrap(), value);
}

#[test]
fn every_reader_rejects_duplicate_object_keys() {
    let recording = String::from_utf8_lossy(RECORDING).replace(
        r#""scope":{}"#,
        r#""scope":{"Device":["A"],"Device":["B"]}"#,
    );
    let mapping = String::from_utf8_lossy(MAPPING)
        .replace(r#""field":"count""#, r#""field":"count","field":"other""#);
    let report = report().to_string().replace(
        r#""status":"matched""#,
        r#""status":"matched","status":"unresolved""#,
    );
    assert!(matches!(
        decode_recording(recording.as_bytes()),
        Err(DecodeError::Json(_))
    ));
    assert!(matches!(
        decode_mapping(mapping.as_bytes()),
        Err(DecodeError::Json(_))
    ));
    assert!(matches!(
        decode_recording_check(report.as_bytes()),
        Err(DecodeError::Json(_))
    ));
}

#[test]
fn rejects_positional_structs_and_extra_commands_at_the_boundary() {
    let mut recording: Value = serde_json::from_slice(RECORDING).unwrap();
    recording["initial"][0]["value"] = json!({"kind":"atom","value":["Device","A"]});
    assert!(matches!(
        decode_recording(recording.to_string().as_bytes()),
        Err(DecodeError::ObjectShape)
    ));
    recording["initial"] = Value::Null;
    let step = json!({"command":"consume","arguments":[],"reply":null,"destination":null});
    recording["steps"] = json!(vec![step.clone(); RECORDING_STEP_LIMIT]);
    assert!(decode_recording(recording.to_string().as_bytes()).is_ok());
    recording["steps"].as_array_mut().unwrap().push(step);
    assert!(matches!(
        decode_recording(recording.to_string().as_bytes()),
        Err(DecodeError::Inventory)
    ));

    let mut padded = RECORDING.to_vec();
    padded.resize(RECORDING_BYTE_LIMIT, b' ');
    assert!(decode_recording(&padded).is_ok());
    padded.push(b' ');
    assert!(matches!(
        decode_recording(&padded),
        Err(DecodeError::ByteLimit)
    ));

    let mut value = report();
    value["result"] = json!({
        "status":"mismatch", "step":0,
        "observed":{"command":null,"arguments":[],"reply":null,"fields":[]},
        "expected_examples":vec![json!({"action":null,"reply":null,"fields":[]}); EXPECTED_OBSERVATION_LIMIT],
    });
    assert!(decode_recording_check(value.to_string().as_bytes()).is_ok());
    value["result"]["expected_examples"]
        .as_array_mut()
        .unwrap()
        .push(json!({"action":null,"reply":null,"fields":[]}));
    assert!(matches!(
        decode_recording_check(value.to_string().as_bytes()),
        Err(DecodeError::ObjectShape)
    ));
}

#[test]
fn rejects_unknown_versions_and_invalid_work_counts() {
    let mut value = report();
    for invalid in [
        json!(""),
        json!("+1"),
        json!("01"),
        json!("1\n"),
        json!("18446744073709551616"),
        json!(1),
    ] {
        value["work"] = invalid;
        assert!(matches!(
            decode_recording_check(value.to_string().as_bytes()),
            Err(DecodeError::Data(_))
        ));
    }
    value["work"] = json!("2");
    value["work_limit"] = json!("1");
    assert!(matches!(
        decode_recording_check(value.to_string().as_bytes()),
        Err(DecodeError::WorkCounts)
    ));
    value["work"] = json!("0");
    value["schema"] = json!("model-workbench/recording-check/v2");
    assert!(matches!(
        decode_recording_check(value.to_string().as_bytes()),
        Err(DecodeError::Data(_))
    ));
}

#[test]
fn recording_completeness_constrains_the_reported_outcome() {
    let accepted = |value: &Value| decode_recording_check(value.to_string().as_bytes()).is_ok();
    for (completion, complete) in [("interrupted", false), ("complete", true)] {
        let mut value = report();
        value["completion"] = json!(completion);
        assert_eq!(accepted(&value), complete, "matched / {completion}");

        value["result"] = json!({"status":"unresolved", "step":1, "reason":"interrupted"});
        assert_eq!(accepted(&value), !complete, "interruption / {completion}");

        for reason in ["budget", "missing_observation"] {
            value["result"] = json!({"status":"unresolved", "step":0, "reason":reason});
            assert!(accepted(&value), "{reason} / {completion}");
        }
        value["result"] = json!({
            "status":"mismatch", "step":0,
            "observed":{"command":null,"arguments":[],"reply":null,"fields":[]},
            "expected_examples":[]
        });
        assert!(accepted(&value), "mismatch / {completion}");
    }
}

#[test]
fn report_positions_fit_the_maximum_recording() {
    let mut value = report();
    value["result"]["steps"] = json!(RECORDING_STEP_LIMIT);
    assert!(matches!(
        decode_recording_check(value.to_string().as_bytes()),
        Err(DecodeError::Inventory)
    ));
    for (reason, step, accepted) in [
        ("budget", RECORDING_STEP_LIMIT, true),
        ("budget", RECORDING_STEP_LIMIT + 1, false),
        ("missing_observation", RECORDING_STEP_LIMIT + 1, false),
        ("interrupted", RECORDING_STEP_LIMIT + 1, true),
        ("interrupted", RECORDING_STEP_LIMIT + 2, false),
        ("interrupted", 0, false),
    ] {
        value["completion"] = json!(if reason == "interrupted" {
            "interrupted"
        } else {
            "complete"
        });
        value["result"] = json!({"status":"unresolved","step":step,"reason":reason});
        assert_eq!(
            decode_recording_check(value.to_string().as_bytes()).is_ok(),
            accepted
        );
    }
    value["result"] = json!({
        "status":"mismatch", "step":RECORDING_STEP_LIMIT+1,
        "observed":{"command":"deliver","arguments":[],"reply":"applied","fields":[]},
        "expected_examples":[],
    });
    assert!(matches!(
        decode_recording_check(value.to_string().as_bytes()),
        Err(DecodeError::Inventory)
    ));
}
