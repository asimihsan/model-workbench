use model_workbench_protocol::wire::reduction::ReductionRequest;
use proptest::prelude::*;
use serde_json::{Value, json};

fn input(operation: &str) -> Value {
    json!({"operation":operation,"source":" m\n","request":{
        "scenario":"A","property":"P","work_limit":"0","classes":[]}})
}

#[test]
fn inspect_and_check_bind_the_distinct_operations_to_the_same_selection() {
    let inspect = input("inspect_reduction");
    let parsed = serde_json::from_value::<ReductionRequest<'_>>(inspect.clone()).unwrap();
    assert!(matches!(parsed, ReductionRequest::InspectReduction(_)));
    assert_eq!(serde_json::to_value(parsed).unwrap(), inspect);

    let check = input("check_reduced_safety");
    let parsed = serde_json::from_value::<ReductionRequest<'_>>(check.clone()).unwrap();
    assert!(matches!(parsed, ReductionRequest::CheckReducedSafety(_)));
    assert_eq!(serde_json::to_value(parsed).unwrap(), check);
}

#[test]
fn reduction_requests_reject_nonrecords_and_noncanonical_limits() {
    for operation in ["inspect_reduction", "check_reduced_safety"] {
        for (field, value) in [
            ("analysis_work_limit", Value::Null),
            ("analysis_work_limit", json!(0)),
            ("analysis_work_limit", json!("00")),
            ("work_limit", json!("18446744073709551616")),
            ("classes", json!([["Sort", ["First", "Second"]]])),
            (
                "classes",
                json!([{"sort":"Sort","members":["First"],"extra":true}]),
            ),
            ("classes", Value::Null),
        ] {
            let mut request = input(operation);
            request["request"][field] = value;
            assert!(
                serde_json::from_value::<ReductionRequest<'_>>(request).is_err(),
                "{field}"
            );
        }
        let mut request = input(operation);
        request["request"] = json!(["A", "P", "0", null, []]);
        assert!(serde_json::from_value::<ReductionRequest<'_>>(request).is_err());
        let repeated = input(operation).to_string().replacen(
            r#""classes":[]"#,
            r#""classes":[],"classes":[]"#,
            1,
        );
        let error = serde_json::from_str::<ReductionRequest<'_>>(&repeated).unwrap_err();
        assert!(error.to_string().contains("duplicate"));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn reduction_keeps_the_ordered_classes_and_full_decimal_allowances(
        members in prop::collection::vec("[a-z]{1,8}", 2..=17),
        analysis in prop::sample::select(vec![0, 1, 9_007_199_254_740_993, u64::MAX]),
        work in any::<u64>(),
    ) {
        let mut request = input("check_reduced_safety");
        request["request"]["classes"] = json!([{"sort":"Z","members":members},{"sort":"A","members":["y","x"]}]);
        request["request"]["analysis_work_limit"] = json!(analysis.to_string());
        request["request"]["work_limit"] = json!(work.to_string());
        let parsed = serde_json::from_value::<ReductionRequest<'_>>(request.clone()).unwrap();
        prop_assert_eq!(serde_json::to_value(parsed).unwrap(), request);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn reduction_wire_schema_requires_record_classes_and_optional_nonnull_limit() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-reduction-request")
        .unwrap();
    let root: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let variants = root["oneOf"].as_array().unwrap();
    assert_eq!(variants.len(), 2);
    assert!(
        variants
            .iter()
            .all(|branch| branch["additionalProperties"] == false)
    );
    let request = &root["$defs"]["Request"];
    assert_eq!(
        request["properties"]["analysis_work_limit"]["$ref"],
        "#/$defs/WorkUnits"
    );
    assert!(
        !request["required"]
            .as_array()
            .unwrap()
            .contains(&json!("analysis_work_limit"))
    );
    assert_eq!(
        request["properties"]["classes"]["items"]["$ref"],
        "#/$defs/AtomClass"
    );
    assert_eq!(root["$defs"]["AtomClass"]["additionalProperties"], false);
}

#[cfg(feature = "report-schema")]
#[test]
fn reply_roots_keep_distinct_evidence_and_require_presentation() {
    let schema = |name: &str| -> Value {
        let entry = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        serde_json::from_slice(&entry.bytes().unwrap()).unwrap()
    };
    let request = schema("wire-reduction-request");
    assert_eq!(
        request["x-workbench-presentation-policy"],
        json!({"inspect_reduction":true,"check_reduced_safety":true})
    );
    let plan = schema("wire-reduction-plan-reply");
    let plan_defs = &plan["$defs"];
    assert_eq!(
        plan_defs["Report"]["properties"]["decision"]["$ref"],
        "#/$defs/Decision"
    );
    assert!(plan_defs.get("Run").is_none());
    let check = schema("wire-reduced-check-reply");
    let check_defs = &check["$defs"];
    assert_eq!(
        check_defs["Run"]["properties"]["report"]["$ref"],
        "#/$defs/Report"
    );
    assert!(
        check_defs["Run"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("trace"))
    );
    assert_eq!(
        check_defs["Report"]["properties"]["check"]["$ref"],
        "#/$defs/Check"
    );
    for (definition, field, reference) in [
        ("Request", "binding_strategy", "BindingStrategy"),
        ("Request", "empty_cache_limits", "EmptyCacheLimits"),
        ("Report", "binding_execution", "BindingExecution"),
        ("Report", "empty_cache_execution", "EmptyCacheExecution"),
        ("Report", "trace", "Publication"),
    ] {
        assert_eq!(
            check_defs[definition]["properties"][field]["$ref"],
            format!("#/$defs/{reference}")
        );
    }
    assert_eq!(
        check_defs["Request"]["properties"]["trace_requested"]["const"],
        true
    );
    let publication = check_defs["Publication"]["oneOf"].as_array().unwrap();
    assert!(
        publication
            .iter()
            .all(|branch| branch["additionalProperties"] == false)
    );
    for defs in [plan_defs, check_defs] {
        assert_eq!(
            defs["Report"]["properties"]["source_sha256"]["type"],
            "string"
        );
        assert_eq!(defs["Engine"]["additionalProperties"], false);
        assert_eq!(
            defs["Request"]["properties"]["analysis_work_limit"]["$ref"],
            "#/$defs/WorkUnits"
        );
    }
}
