use model_workbench_protocol::wire::observation::ObservationRequest;
use proptest::prelude::*;
use serde_json::{Value, json};

fn observation(operation: &str) -> Value {
    json!({"operation":operation,"source":" m\n","scenario":"A","property":"P","work_limit":"0"})
}

#[test]
fn static_inspection_and_both_coverage_paths_keep_their_operation_identity() {
    for operation in ["inspect_property", "invariant_coverage", "pending_coverage"] {
        let request = observation(operation);
        let parsed = serde_json::from_value::<ObservationRequest<'_>>(request.clone()).unwrap();
        let actual = match &parsed {
            ObservationRequest::InspectProperty(_) => "inspect_property",
            ObservationRequest::InvariantCoverage(_) => "invariant_coverage",
            ObservationRequest::PendingCoverage(_) => "pending_coverage",
        };
        assert_eq!(actual, operation);
        assert_eq!(serde_json::to_value(parsed).unwrap(), request);
    }
}

#[test]
fn observation_rejects_positional_inputs_duplicate_keys_and_alternate_work_spellings() {
    let positional = r#"["invariant_coverage","m","A","P","0"]"#;
    let error = serde_json::from_str::<ObservationRequest<'_>>(positional).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("expected an observation request object")
    );
    let duplicate = observation("inspect_property").to_string().replacen(
        r#""work_limit":"0""#,
        r#""work_limit":"0","work_limit":"1""#,
        1,
    );
    let error = serde_json::from_str::<ObservationRequest<'_>>(&duplicate).unwrap_err();
    assert!(error.to_string().contains("duplicate"));
    for value in [
        json!(0),
        json!("00"),
        json!("18446744073709551616"),
        Value::Null,
    ] {
        let mut request = observation("pending_coverage");
        request["work_limit"] = value;
        assert!(serde_json::from_value::<ObservationRequest<'_>>(request).is_err());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn work_budget_survives_the_portable_round_trip(
        work in prop::sample::select(vec![0, 1, 9_007_199_254_740_993, u64::MAX]),
        operation in prop::sample::select(vec!["inspect_property","invariant_coverage","pending_coverage"]),
        property in "[a-z]{1,32}",
    ) {
        let mut request = observation(operation);
        request["work_limit"] = json!(work.to_string());
        request["property"] = json!(property);
        let parsed = serde_json::from_value::<ObservationRequest<'_>>(request.clone()).unwrap();
        prop_assert_eq!(serde_json::to_value(parsed).unwrap(),request);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn observation_replies_have_distinct_roots_and_explicit_presentation_policy() {
    let schema = |name: &str| -> Value {
        let entry = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        serde_json::from_slice(&entry.bytes().unwrap()).unwrap()
    };
    let request = schema("wire-observation-request");
    assert_eq!(
        request["x-workbench-presentation-policy"],
        json!({"inspect_property":false,"invariant_coverage":true,"pending_coverage":true})
    );
    for (name, report, field) in [
        ("wire-invariant-coverage-reply", "Report", "branches"),
        ("wire-pending-coverage-reply", "PendingReport", "rows"),
        ("wire-property-influence-reply", "Report", "observations"),
    ] {
        let root = schema(name);
        let report = &root["$defs"][report];
        assert!(report["properties"].get(field).is_some(), "{name}");
        assert_eq!(report["additionalProperties"], false);
    }
}
