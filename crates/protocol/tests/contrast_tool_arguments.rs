use model_workbench_protocol::{
    tools::contrast::ContrastToolArguments, wire::contrast::ContrastRequest,
};
use serde_json::{Value, json};

fn arguments() -> Value {
    json!({"source":"m","mode":"behavior","baseline":"A","alternative":"B","property":"P","work_limit":"0"})
}

#[test]
fn contrast_tool_maps_exact_artifacts_and_bounded_selected_state() {
    let mut input = arguments();
    let base: ContrastToolArguments = serde_json::from_value(input.clone()).unwrap();
    let ContrastRequest::Contrast(base) = base.engine_request();
    assert!(base.instance.is_none() && base.state.is_none() && base.observables.is_empty());
    input["baseline_trace"] = json!(" { \"t\": true }\n");
    input["state"] = json!(u32::MAX);
    input["observables"] = json!(["z", "a"]);
    let explicit: ContrastToolArguments = serde_json::from_value(input.clone()).unwrap();
    input["operation"] = json!("contrast");
    assert_eq!(
        serde_json::to_value(explicit.engine_request()).unwrap(),
        input
    );

    input = arguments();
    input["mode"] = json!("fairness");
    input["instance"] = json!("{ \"bound\": true }");
    let fairness: ContrastToolArguments = serde_json::from_value(input.clone()).unwrap();
    input["operation"] = json!("contrast");
    assert_eq!(
        serde_json::to_value(fairness.engine_request()).unwrap(),
        input
    );
}

#[test]
fn contrast_tool_rejects_explicit_nulls_and_disallowed_observables() {
    for key in ["instance", "baseline_trace", "state", "observables"] {
        let mut input = arguments();
        input[key] = Value::Null;
        assert!(
            serde_json::from_value::<ContrastToolArguments>(input).is_err(),
            "{key}"
        );
    }
    let mut input = arguments();
    input["mode"] = json!("fairness");
    input["observables"] = json!(["a"]);
    assert!(serde_json::from_value::<ContrastToolArguments>(input).is_err());
    for (key, value) in [
        ("observables", json!(["duplicate", "duplicate"])),
        ("state", json!(-1)),
        ("state", json!(u64::from(u32::MAX) + 1)),
        ("work_limit", json!("5000001")),
        ("baseline_trace", json!("🙂".repeat(262_145))),
    ] {
        let mut input = arguments();
        input[key] = value;
        assert!(
            serde_json::from_value::<ContrastToolArguments>(input).is_err(),
            "{key}"
        );
    }
}

#[test]
fn contrast_tool_requires_an_object_with_unique_keys() {
    let positional = r#"["m","behavior","A","B","P","0"]"#;
    let error = serde_json::from_str::<ContrastToolArguments>(positional).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("expected a contrast tool argument record")
    );

    let duplicate = r#"{"source":"m","mode":"behavior","baseline":"A","alternative":"B","property":"P","work_limit":"0","source":"m"}"#;
    let error = serde_json::from_str::<ContrastToolArguments>(duplicate).unwrap_err();
    assert!(error.to_string().contains("duplicate"));
}

#[cfg(feature = "report-schema")]
#[test]
fn contrast_tool_schema_exposes_native_u32_and_bounded_distinct_observables() {
    let root = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "tool-contrast-arguments")
        .unwrap();
    let schema: Value = serde_json::from_slice(&root.bytes().unwrap()).unwrap();
    let fields = &schema["properties"];
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["required"],
        json!([
            "source",
            "mode",
            "baseline",
            "alternative",
            "property",
            "work_limit"
        ])
    );
    assert_eq!(fields["state"]["format"], "uint32");
    assert_eq!(fields["state"]["minimum"], 0);
    assert_eq!(fields["observables"]["maxItems"], 16);
    assert_eq!(fields["observables"]["uniqueItems"], true);
    assert_eq!(fields["baseline_trace"]["maxLength"], 1_048_576);
}
