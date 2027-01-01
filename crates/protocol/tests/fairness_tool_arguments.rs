use model_workbench_protocol::tools::fairness::{
    CompareFairnessToolArguments, InspectFairnessToolArguments, RelaxFairnessToolArguments,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn comparison() -> Value {
    json!({"source":"m","scenarios":["z","a"],"property":"P","work_limit":"0"})
}

#[test]
fn scenario_repeats_are_valid_without_coordinates_and_defaults_stay_explicit() {
    let mut input = comparison();
    input["scenarios"] = json!(["z", "z"]);
    let parsed: CompareFairnessToolArguments = serde_json::from_value(input.clone()).unwrap();
    input["operation"] = json!("compare_fairness");
    input["reuse_graph"] = json!(true);
    assert_eq!(
        serde_json::to_value(parsed.engine_request()).unwrap(),
        input
    );

    let mut singleton = comparison();
    singleton["scenarios"] = json!(["z"]);
    singleton["coordinates"] = json!([[]]);
    singleton["reuse_graph"] = json!(false);
    let parsed: CompareFairnessToolArguments = serde_json::from_value(singleton.clone()).unwrap();
    singleton["operation"] = json!("compare_fairness");
    assert_eq!(
        serde_json::to_value(parsed.engine_request()).unwrap(),
        singleton
    );
}

#[test]
fn comparison_keeps_a_pinned_sixty_four_row_request() {
    let mut input = comparison();
    input["scenarios"] = json!(vec!["z"; 64]);
    input["instance"] = json!(" { \"bound\": true }\n");
    let parsed: CompareFairnessToolArguments = serde_json::from_value(input.clone()).unwrap();
    input["operation"] = json!("compare_fairness");
    input["reuse_graph"] = json!(true);
    assert_eq!(
        serde_json::to_value(parsed.engine_request()).unwrap(),
        input
    );
    input.as_object_mut().unwrap().remove("operation");
    for (key, value) in [
        ("scenarios", json!(vec!["z"; 65])),
        ("reuse_graph", Value::Null),
        ("instance", Value::Null),
    ] {
        let mut invalid = input.clone();
        invalid[key] = value;
        assert!(
            serde_json::from_value::<CompareFairnessToolArguments>(invalid).is_err(),
            "{key}"
        );
    }
}

#[test]
fn public_fairness_tool_records_reject_duplicate_keys_and_positions() {
    let positional = r#"["m","z","P","0"]"#;
    let error = serde_json::from_str::<InspectFairnessToolArguments>(positional).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("expected a fairness tool argument record")
    );

    let duplicate = r#"{"source":"m","scenario":"z","property":"P","work_limit":"0","source":"m"}"#;
    let error = serde_json::from_str::<RelaxFairnessToolArguments>(duplicate).unwrap_err();
    assert!(error.to_string().contains("duplicate"));
}

#[test]
fn relaxation_uses_the_same_operand_bounds_and_the_exact_artifact() {
    let original = json!({"source":"m","scenario":"z","property":"P","work_limit":"5000000",
        "instance":" { \"bound\": true }\n"});
    let inspect: InspectFairnessToolArguments = serde_json::from_value(original.clone()).unwrap();
    let mut request = original.clone();
    request["operation"] = json!("inspect_fairness");
    assert_eq!(
        serde_json::to_value(inspect.engine_request()).unwrap(),
        request
    );
    let mut selected = original.clone();
    selected["evidence_row"] = json!(63);
    let relax: RelaxFairnessToolArguments = serde_json::from_value(selected.clone()).unwrap();
    selected["operation"] = json!("relax_fairness");
    assert_eq!(
        serde_json::to_value(relax.engine_request()).unwrap(),
        selected
    );
    for (field, value) in [
        ("instance", Value::Null),
        ("instance", json!("é".repeat(524_289))),
        ("work_limit", json!("5000001")),
    ] {
        let mut invalid = original.clone();
        invalid[field] = value;
        assert!(serde_json::from_value::<InspectFairnessToolArguments>(invalid.clone()).is_err());
        assert!(serde_json::from_value::<RelaxFairnessToolArguments>(invalid).is_err());
    }
    for value in [Value::Null, json!(64), json!("0")] {
        let mut invalid = original.clone();
        invalid["evidence_row"] = value;
        assert!(serde_json::from_value::<RelaxFairnessToolArguments>(invalid).is_err());
    }
}

#[test]
fn coordinates_reject_mismatched_rows_axes_and_scenarios() {
    for (scenarios, coordinates) in [
        (json!(["z", "a"]), json!([[0]])),
        (json!(["z", "a"]), json!([[0], [0]])),
        (json!(["z", "a"]), json!([[0], [0, 1]])),
        (json!(["z", "a"]), json!([[256], [0]])),
        (json!(["z", "z"]), json!([[0], [1]])),
        (json!(["z", "a"]), Value::Null),
        (json!(["z"]), json!([vec![0; 65]])),
    ] {
        let mut input = comparison();
        input["scenarios"] = scenarios;
        input["coordinates"] = coordinates;
        assert!(serde_json::from_value::<CompareFairnessToolArguments>(input).is_err());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn paired_coordinates_keep_the_caller_order(
        start in any::<u8>(),
        suffix in prop::collection::vec(any::<u8>(), 0..=63),
        reuse in any::<bool>(),
    ) {
        let left: Vec<_> = std::iter::once(start).chain(suffix.iter().copied()).collect();
        let right: Vec<_> = std::iter::once(start.wrapping_add(1)).chain(suffix).collect();
        let mut input = comparison();
        input["coordinates"] = json!([left, right]);
        input["reuse_graph"] = json!(reuse);
        let parsed: CompareFairnessToolArguments = serde_json::from_value(input.clone()).unwrap();
        input["operation"] = json!("compare_fairness");
        prop_assert_eq!(serde_json::to_value(parsed.engine_request()).unwrap(), input);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn tool_schema_exposes_repeated_scenarios_and_bounded_unique_coordinates() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "tool-compare-fairness-arguments")
        .unwrap();
    let root: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let fields = &root["properties"];
    assert_eq!(fields["scenarios"]["maxItems"], 64);
    assert!(fields["scenarios"].get("uniqueItems").is_none());
    let coordinates = &fields["coordinates"];
    assert_eq!(coordinates["type"], "array");
    assert_eq!(coordinates["maxItems"], 64);
    assert_eq!(coordinates["uniqueItems"], true);
    assert_eq!(coordinates["items"]["maxItems"], 64);
    assert_eq!(coordinates["items"]["items"]["format"], "uint8");
    assert!(
        !root["required"]
            .as_array()
            .unwrap()
            .contains(&json!("coordinates"))
    );
}
