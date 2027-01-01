use model_workbench_protocol::tools::observation::{ObservationTool, ObservationToolArguments};
use serde_json::{Value, json};

fn input() -> Value {
    json!({"source":" m\n","scenario":"A","property":"P","work_limit":"5000000"})
}

#[test]
fn observations_translate_only_the_operation_and_preserve_exact_operands() {
    for (tool, operation) in [
        (ObservationTool::InspectProperty, "inspect_property"),
        (ObservationTool::InvariantCoverage, "invariant_coverage"),
        (ObservationTool::PendingCoverage, "pending_coverage"),
    ] {
        let mut request = input();
        let parsed: ObservationToolArguments = serde_json::from_value(request.clone()).unwrap();
        request["operation"] = json!(operation);
        assert_eq!(
            serde_json::to_value(parsed.engine_request(tool)).unwrap(),
            request
        );
    }
}

#[test]
fn observations_preserve_the_utf8_tool_limits_and_closed_record() {
    for (field, value) in [
        ("source", json!("🙂".repeat(65_537))),
        ("scenario", json!("　")),
        ("property", json!("é".repeat(32_769))),
        ("work_limit", json!("5000001")),
        ("work_limit", json!(0)),
        ("extra", json!(true)),
    ] {
        let mut request = input();
        request[field] = value;
        assert!(
            serde_json::from_value::<ObservationToolArguments>(request).is_err(),
            "{field}"
        );
    }
    let positional = r#"["m","A","P","0"]"#;
    let error = serde_json::from_str::<ObservationToolArguments>(positional).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("expected an observation tool argument record")
    );
    let duplicate = r#"{"source":"m","scenario":"A","property":"P","work_limit":"0","source":"m"}"#;
    let error = serde_json::from_str::<ObservationToolArguments>(duplicate).unwrap_err();
    assert!(error.to_string().contains("duplicate"));
}

#[cfg(feature = "report-schema")]
#[test]
fn the_three_tool_roots_have_the_same_bounded_fields() {
    let roots = [
        "tool-inspect-property-arguments",
        "tool-invariant-coverage-arguments",
        "tool-pending-coverage-arguments",
    ];
    let schemas: Vec<Value> = roots
        .iter()
        .map(|name| {
            let entry = model_workbench_protocol::schema_catalog::ENTRIES
                .iter()
                .find(|entry| entry.name == *name)
                .unwrap();
            serde_json::from_slice(&entry.bytes().unwrap()).unwrap()
        })
        .collect();
    let schema = &schemas[0];
    assert!(schemas.iter().all(|other| other == schema));
    assert_eq!(
        schema["required"],
        json!(["source", "scenario", "property", "work_limit"])
    );
    assert_eq!(schema["properties"]["source"]["maxLength"], 262144);
    assert_eq!(schema["properties"]["property"]["maxLength"], 65536);
    assert_eq!(schema["additionalProperties"], false);
}
