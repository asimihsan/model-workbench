use model_workbench_protocol::tools::continuation::{
    ContinuationCheckToolArguments, ContinuationChoicesToolArguments,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn branch() -> Value {
    json!({"source":"m","scenario":"A","property":"P","work_limit":"4",
        "instance":" { \"x\": 1 }\n","trace":" { \"prefix\": true }\n","through":0})
}

#[test]
fn choices_use_public_bounds_and_preserve_the_exact_artifacts() {
    let mut request = branch();
    request["limit"] = json!(64);
    let arguments: ContinuationChoicesToolArguments =
        serde_json::from_value(request.clone()).unwrap();
    let limit = request.as_object_mut().unwrap().remove("limit").unwrap();
    request["operation"] = json!("continuation");
    request["command"] = json!({"kind":"choices","limit":limit});
    assert_eq!(
        serde_json::to_value(arguments.engine_request()).unwrap(),
        request
    );

    for (key, value) in [
        ("limit", json!(0)),
        ("limit", json!(65)),
        ("through", json!(u64::from(u32::MAX) + 1)),
        ("instance", Value::Null),
        ("trace", json!("🙂".repeat(262_145))),
        ("work_limit", json!("5000001")),
        ("extra", json!(true)),
    ] {
        let mut input = branch();
        input["limit"] = json!(1);
        input[key] = value;
        assert!(
            serde_json::from_value::<ContinuationChoicesToolArguments>(input).is_err(),
            "{key}"
        );
    }
}

#[test]
fn checked_steps_reject_mutated_or_lossy_text() {
    let mut request = branch();
    for text in [
        r#"{"action":"go","arguments":[],"destination":[],"action":"go"}"#,
        r#"{"action":"go","arguments":[1],"destination":[]}"#,
        r#"{"action":"go","arguments":[],"destination":[],"extra":true}"#,
        r#"{"action":"\u0067o","arguments":[],"destination":[]}"#,
        r#"{"action":"go", "arguments":[],"destination":[]}"#,
        r#"{"action":"go","arguments":[],"destination":[{"name":"n","value":{"kind":"nat","value":4294967296}}]}"#,
        r#"{"action":"go","arguments":[],"destination":[{"name":"n","value":{"kind":"nat","value":-0}}]}"#,
    ] {
        request["selected"] = json!(text);
        assert!(
            serde_json::from_value::<ContinuationCheckToolArguments>(request.clone()).is_err(),
            "{text}"
        );
    }
}

#[test]
fn compact_selected_step_keeps_json_string_escapes() {
    let text = r#"{"action":"quote\" backslash\\ newline\n unit\u001f","arguments":[],"destination":[{"name":"v","value":{"kind":"nat","value":4294967295}}]}"#;
    let mut request = branch();
    request["selected"] = json!(text);
    let parsed: ContinuationCheckToolArguments = serde_json::from_value(request.clone()).unwrap();
    assert_eq!(serde_json::to_value(&parsed).unwrap(), request);
    let wire = serde_json::to_value(parsed.engine_request()).unwrap();
    assert_eq!(
        wire["command"]["selected"],
        serde_json::from_str::<Value>(text).unwrap()
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn selected_step_allows_either_key_order_without_changing_text(
        action in "[a-zé 🙂]{1,8}",
        natural in any::<u32>(),
        reordered in any::<bool>(),
    ) {
        let action = serde_json::to_string(&action).unwrap();
        let destination = format!(r#"[{{"name":"n","value":{{"kind":"nat","value":{natural}}}}}]"#);
        let text = if reordered {
            format!(r#"{{"destination":{destination},"arguments":[],"action":{action}}}"#)
        } else {
            format!(r#"{{"action":{action},"arguments":[],"destination":{destination}}}"#)
        };
        let mut request = branch();
        request["selected"] = json!(text);
        let args: ContinuationCheckToolArguments = serde_json::from_value(request.clone()).unwrap();
        prop_assert_eq!(serde_json::to_value(&args).unwrap(), request.clone());
        request.as_object_mut().unwrap().remove("selected");
        request["operation"] = json!("continuation");
        request["command"] = json!({"kind":"check","selected":serde_json::from_str::<Value>(&text).unwrap()});
        prop_assert_eq!(serde_json::to_value(args.engine_request()).unwrap(), request);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn tool_schema_advertises_the_lower_choice_bound_and_compact_step_text() {
    let schema = |name: &str| -> Value {
        let entry = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        serde_json::from_slice(&entry.bytes().unwrap()).unwrap()
    };
    let choices = schema("tool-continuation-choices-arguments");
    assert_eq!(choices["additionalProperties"], false);
    assert_eq!(choices["properties"]["limit"]["minimum"], 1);
    assert_eq!(choices["properties"]["limit"]["maximum"], 64);
    assert_eq!(choices["properties"]["through"]["format"], "uint32");
    let check = schema("tool-continuation-check-arguments");
    assert_eq!(check["additionalProperties"], false);
    assert_eq!(check["properties"]["selected"]["maxLength"], 65536);
    assert_eq!(check["required"].as_array().unwrap().len(), 8);
}
