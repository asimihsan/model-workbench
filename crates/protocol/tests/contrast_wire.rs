use model_workbench_protocol::{WorkUnits, contrast::v1::Mode, wire::contrast::ContrastRequest};
use serde_json::{Value, json};

fn request() -> Value {
    json!({
        "operation": "contrast", "mode": "behavior", "source": "m",
        "baseline": "A", "alternative": "B", "property": "P"
    })
}

#[test]
fn contrast_keeps_exact_inputs_and_normalizes_omitted_options() {
    let ContrastRequest::Contrast(defaults) = serde_json::from_value(request()).unwrap();
    assert!(defaults.instance.is_none());
    assert!(defaults.baseline_trace.is_none());
    assert!(defaults.observables.is_empty());
    assert!(defaults.state.is_none());
    assert!(defaults.work_limit.is_none());
    let mut input = request();
    for (key, value) in [
        ("instance", json!("{ \"config\": true }")),
        ("baseline_trace", json!("x\ny\n")),
        ("work_limit", json!("18446744073709551615")),
        ("state", json!(u32::MAX)),
        ("observables", json!(["z", "a"])),
    ] {
        input[key] = value;
    }
    let typed: ContrastRequest = serde_json::from_value(input.clone()).unwrap();
    assert_eq!(serde_json::to_value(&typed).unwrap(), input);
    let ContrastRequest::Contrast(fields) = typed;
    assert_eq!(fields.mode, Mode::Behavior);
    assert_eq!(fields.work_limit, Some(WorkUnits(u64::MAX)));
}

#[test]
fn contrast_disallows_invalid_wire_shapes() {
    for (key, value) in [
        ("operation", json!("replay")),
        ("mode", json!(["fairness"])),
        ("work_limit", json!(1)),
        ("work_limit", json!("01")),
        ("state", json!(-1)),
        ("state", json!(u64::from(u32::MAX) + 1)),
        ("observables", json!(null)),
        ("surplus", json!(false)),
    ] {
        let mut input = request();
        input[key] = value;
        assert!(
            serde_json::from_value::<ContrastRequest>(input).is_err(),
            "{key}"
        );
    }
    let duplicated = request()
        .to_string()
        .replacen('{', "{\"source\":\"first\",", 1);
    assert!(serde_json::from_str::<ContrastRequest>(&duplicated).is_err());
}

#[cfg(feature = "report-schema")]
#[test]
fn contrast_schema_keeps_the_operation_closed_and_work_decimal() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-contrast-request")
        .unwrap();
    let schema: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let request = schema["oneOf"]
        .as_array()
        .map_or(&schema, |branches| &branches[0]);
    assert_eq!(request["additionalProperties"], false);
    assert_eq!(request["properties"]["operation"]["const"], "contrast");
    let required = request["required"].as_array().unwrap();
    for name in [
        "source",
        "mode",
        "baseline",
        "alternative",
        "property",
        "operation",
    ] {
        assert!(required.contains(&json!(name)), "{name}");
    }
    assert!(!required.contains(&json!("work_limit")));
    assert!(schema["$defs"]["WorkUnits"]["pattern"].is_string());
    assert_eq!(schema["$defs"]["WorkUnits"]["type"], "string");
    assert_eq!(
        schema["$defs"]["Mode"]["enum"],
        json!(["fairness", "behavior"])
    );
}

#[test]
fn contrast_normalizes_explicit_nulls_and_rejects_positional_arrays() {
    let expected = request();
    let mut nullable = expected.clone();
    for key in ["instance", "baseline_trace", "state", "work_limit"] {
        nullable[key] = Value::Null;
    }
    let decoded: ContrastRequest = serde_json::from_value(nullable).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), expected);
    let positional = json!([
        "contrast",
        "m",
        "behavior",
        "A",
        "B",
        "P",
        null,
        null,
        [],
        null,
        null
    ]);
    assert!(serde_json::from_value::<ContrastRequest>(positional).is_err());
}

#[cfg(feature = "report-schema")]
#[test]
fn contrast_reply_export_models_closed_typed_evidence() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-contrast-reply")
        .unwrap();
    let schema: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let success = &schema["anyOf"][0]["properties"];
    assert_eq!(success["ok"]["const"], true);
    let root = success["report"]["$ref"].as_str().unwrap();
    let report = schema.pointer(root.strip_prefix('#').unwrap()).unwrap();
    assert_eq!(report["additionalProperties"], false);
    assert_eq!(report["properties"]["kind"]["$ref"], "#/$defs/ContrastKind");
    for field in [
        "baseline",
        "alternative",
        "assessment",
        "selected_state",
        "work",
    ] {
        assert!(
            report["required"]
                .as_array()
                .unwrap()
                .contains(&json!(field)),
            "{field}"
        );
    }
    assert!(
        !report["required"]
            .as_array()
            .unwrap()
            .contains(&json!("observables"))
    );
    assert_eq!(
        schema["$defs"]["ContrastSide"]["additionalProperties"],
        false
    );
    assert_eq!(
        schema["$defs"]["SelectedState"]["additionalProperties"],
        false
    );
    assert_eq!(
        schema["$defs"]["SearchResult"]["additionalProperties"],
        false
    );
    for record in ["SelectionInfo", "CheckStatistics"] {
        assert_eq!(
            schema["$defs"][record]["additionalProperties"], false,
            "{record}"
        );
    }
    assert!(
        schema["$defs"]["SelectionInfo"]["properties"]["scope"]["additionalProperties"].is_object()
    );
}
