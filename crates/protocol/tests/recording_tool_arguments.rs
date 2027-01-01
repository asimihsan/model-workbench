use model_workbench_protocol::tools::recording::{
    CheckRecordingToolArguments, RecordingContinuationToolArguments, RecordingResponseToolArguments,
};
use serde_json::{Value, json};

fn check() -> Value {
    json!({"source":" m\n","scenario":"A","work_limit":"5000000",
        "mapping_kind":"operation","mapping":" { \"map\": 1 }\n",
        "recording":" { \"recording\": 1 }\n"})
}

fn response() -> Value {
    json!({"source":" m\n","property":"P","work_limit":"0",
        "recording_report":" { \"recording\": \"🙂\" }\n","grounding":"[]"})
}

#[test]
fn check_preserves_artifact_text_and_rejects_unadvertised_mapping_operands() {
    let mut input = check();
    let parsed: CheckRecordingToolArguments = serde_json::from_value(input.clone()).unwrap();
    input["operation"] = json!("check_recording");
    assert_eq!(
        serde_json::to_value(parsed.engine_request()).unwrap(),
        input
    );
    for (field, bad) in [
        ("mapping", json!("é".repeat(32_769))),
        ("recording", json!("🙂".repeat(65_537))),
        ("mapping_kind", json!(["operation"])),
        ("work_limit", Value::Null),
    ] {
        let mut invalid = check();
        invalid[field] = bad;
        assert!(
            serde_json::from_value::<CheckRecordingToolArguments>(invalid).is_err(),
            "{field}"
        );
    }
}

#[test]
fn response_grounding_preserves_order_and_one_compact_spelling() {
    let mut input = response();
    let selected = r#"[{"value":{"kind":"atom","value":{"sort":"A","name":"a\"🙂"}},"name":"z"},{"name":"b","value":{"kind":"nat","value":4294967295}}]"#;
    input["grounding"] = json!(selected);
    let parsed: RecordingResponseToolArguments = serde_json::from_value(input.clone()).unwrap();
    assert_eq!(serde_json::to_value(&parsed).unwrap(), input);
    input["grounding"] = serde_json::from_str(selected).unwrap();
    input["operation"] = json!("recording_response");
    assert_eq!(
        serde_json::to_value(parsed.engine_request()).unwrap(),
        input
    );

    for value in [
        json!([]),
        json!(" []"),
        json!("[1]"),
        json!(r#"[{"name":"z","value":{"kind":"bool","value":true},"name":"z"}]"#),
        json!(r#"[{"name":"\u007a","value":{"kind":"bool","value":true}}]"#),
        json!(r#"[{"name":"z","value":{"kind":"atom","value":{"sort":"A","name":"\ud800"}}}]"#),
    ] {
        let mut invalid = response();
        invalid["grounding"] = value;
        assert!(serde_json::from_value::<RecordingResponseToolArguments>(invalid).is_err());
    }
}

#[test]
fn continuation_accepts_initial_and_maximum_triggers_with_the_same_branch_arguments() {
    for trigger in [0, 256] {
        let mut input = response();
        input["trigger"] = json!(trigger);
        let parsed: RecordingContinuationToolArguments =
            serde_json::from_value(input.clone()).unwrap();
        input["grounding"] = json!([]);
        input["operation"] = json!("recording_continuation");
        assert_eq!(
            serde_json::to_value(parsed.engine_request()).unwrap(),
            input
        );
    }
    for trigger in [json!(-1), json!(257), json!("0"), Value::Null] {
        let mut input = response();
        input["trigger"] = trigger;
        assert!(serde_json::from_value::<RecordingContinuationToolArguments>(input).is_err());
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn recording_tool_roots_publish_text_byte_budgets_and_trigger_range() {
    let schema = |name: &str| -> Value {
        let entry = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        serde_json::from_slice(&entry.bytes().unwrap()).unwrap()
    };
    let checked = schema("tool-check-recording-arguments");
    assert_eq!(
        checked["properties"]["mapping_kind"]["enum"],
        json!(["observation", "operation"])
    );
    assert_eq!(checked["properties"]["mapping"]["maxLength"], 65536);
    assert_eq!(checked["properties"]["recording"]["maxLength"], 262144);
    let continued = schema("tool-recording-continuation-arguments");
    assert_eq!(
        continued["properties"]["recording_report"]["maxLength"],
        16777216
    );
    assert_eq!(continued["properties"]["grounding"]["minLength"], 2);
    assert_eq!(continued["properties"]["grounding"]["maxLength"], 65536);
    assert_eq!(continued["properties"]["trigger"]["minimum"], 0);
    assert_eq!(continued["properties"]["trigger"]["maximum"], 256);
    assert_eq!(continued["additionalProperties"], false);
}
