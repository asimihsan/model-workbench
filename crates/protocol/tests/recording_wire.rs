use model_workbench_protocol::wire::recording::RecordingRequest;
use proptest::prelude::*;
use serde_json::{Value, json};

fn check() -> Value {
    json!({"operation":"check_recording","source":" m\n","scenario":"A",
        "mapping_kind":"observation","mapping":" { \"m\": 1 }\n",
        "recording":" { \"r\": 1 }\n"})
}

fn response(operation: &str) -> Value {
    json!({"operation":operation,"source":" m\n","property":"P",
        "recording_report":" { \"recording\": \"é\" }\n","grounding":[]})
}

#[test]
fn check_preserves_both_mapping_kinds_and_raw_artifact_text() {
    for mapping_kind in ["observation", "operation"] {
        let mut request = check();
        request["mapping_kind"] = json!(mapping_kind);
        let parsed: RecordingRequest<'_> = serde_json::from_value(request.clone()).unwrap();
        assert!(matches!(parsed, RecordingRequest::CheckRecording(_)));
        assert_eq!(serde_json::to_value(parsed).unwrap(), request);
    }
    let mut request = check();
    request["mapping_kind"] = json!({"observation":null});
    assert!(serde_json::from_value::<RecordingRequest<'_>>(request).is_err());
}

#[test]
fn recording_grounding_requires_records_and_exact_typed_values() {
    for bad in [
        json!(null),
        json!([["v",{"kind":"bool","value":true}]]),
        json!([{"name":"v","value":{"kind":"atom","value":["Sort","a"]}}]),
        json!([{"name":"v","value":{"kind":"nat","value":4294967296u64}}]),
        json!([{"name":"v","value":{"kind":"bool","value":true},"extra":1}]),
    ] {
        let mut request = response("recording_response");
        request["grounding"] = bad;
        assert!(serde_json::from_value::<RecordingRequest<'_>>(request.clone()).is_err());
        request["operation"] = json!("recording_continuation");
        request["trigger"] = json!(0);
        assert!(serde_json::from_value::<RecordingRequest<'_>>(request).is_err());
    }
    let duplicate = response("recording_response").to_string().replacen(
        r#""grounding":[]"#,
        r#""grounding":[],"grounding":[]"#,
        1,
    );
    let error = serde_json::from_str::<RecordingRequest<'_>>(&duplicate).unwrap_err();
    assert!(error.to_string().contains("duplicate"));
}

#[test]
fn omitted_and_explicit_null_work_limits_select_the_default() {
    let mut request = check();
    request["work_limit"] = Value::Null;
    let parsed: RecordingRequest<'_> = serde_json::from_value(request).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), check());
    for work in [json!(0), json!("00"), json!("18446744073709551616")] {
        let mut request = response("recording_continuation");
        request["trigger"] = json!(0);
        request["work_limit"] = work;
        assert!(serde_json::from_value::<RecordingRequest<'_>>(request).is_err());
    }
}

#[test]
fn flattened_continuation_requires_trigger_and_normalizes_nullable_work() {
    let mut default = response("recording_continuation");
    default["trigger"] = json!(0);
    let parsed: RecordingRequest<'_> = serde_json::from_value(default.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), default);
    let mut optional = default.clone();
    optional["work_limit"] = Value::Null;
    let parsed: RecordingRequest<'_> = serde_json::from_value(optional).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), default);

    let mut missing = default.clone();
    missing.as_object_mut().unwrap().remove("trigger");
    assert!(serde_json::from_value::<RecordingRequest<'_>>(missing).is_err());
    default["unknown"] = json!(true);
    assert!(serde_json::from_value::<RecordingRequest<'_>>(default).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn response_and_continuation_keep_exact_ordered_grounding(
        natural in any::<u32>(),
        truth in any::<bool>(),
        trigger in prop::sample::select(vec![0u32,1,u32::MAX]),
        budget in prop::sample::select(vec![0,9_007_199_254_740_993,u64::MAX]),
    ) {
        let mut input = response("recording_response");
        input["grounding"] = json!([
            {"name":"z","value":{"kind":"nat","value":natural}},
            {"name":"a","value":{"kind":"bool","value":truth}}
        ]);
        input["work_limit"] = json!(budget.to_string());
        let parsed: RecordingRequest<'_> = serde_json::from_value(input.clone()).unwrap();
        prop_assert_eq!(serde_json::to_value(parsed).unwrap(), input.clone());
        input["operation"] = json!("recording_continuation");
        input["trigger"] = json!(trigger);
        let parsed: RecordingRequest<'_> = serde_json::from_value(input.clone()).unwrap();
        prop_assert_eq!(serde_json::to_value(parsed).unwrap(), input);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn exported_recording_requests_use_typed_grounding_and_a_numeric_trigger() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-recording-request")
        .unwrap();
    let root: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let branches = root["oneOf"].as_array().unwrap();
    assert_eq!(branches.len(), 3);
    for branch in branches {
        assert_eq!(branch["additionalProperties"], false);
    }
    let continuation = &branches[2]["properties"];
    assert_eq!(continuation["trigger"]["format"], "uint32");
    assert_eq!(
        continuation["grounding"]["items"]["$ref"],
        "#/$defs/Binding"
    );
    assert_eq!(root["$defs"]["Binding"]["additionalProperties"], false);
}

#[cfg(feature = "report-schema")]
#[test]
fn recording_reply_roots_distinguish_check_reports_and_response_kinds() {
    let schema = |name: &str| -> Value {
        let entry = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        serde_json::from_slice(&entry.bytes().unwrap()).unwrap()
    };
    assert_eq!(
        schema("wire-recording-request")["x-workbench-presentation-policy"],
        json!({"check_recording":true,"recording_response":false,"recording_continuation":false})
    );
    let check = schema("wire-recording-check-reply");
    let defs = &check["$defs"];
    assert_eq!(defs["RecordingCheck"]["additionalProperties"], false);
    assert_eq!(
        defs["OperationRecordingCheck"]["additionalProperties"],
        false
    );
    assert!(
        defs["RecordingOutcome"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .all(|branch| branch["additionalProperties"] == false)
    );
    for (name, definition, kind) in [
        (
            "wire-recording-response-reply",
            "RecordingResponse",
            "recording_response",
        ),
        (
            "wire-recording-continuation-reply",
            "RecordingContinuation",
            "recording_continuation",
        ),
    ] {
        let reply = schema(name);
        let defs = &reply["$defs"];
        assert_eq!(defs[definition]["properties"]["kind"]["const"], kind);
        assert_eq!(defs[definition]["additionalProperties"], false);
        assert!(defs.get("RecordingResponseKind").is_none());
    }
}
