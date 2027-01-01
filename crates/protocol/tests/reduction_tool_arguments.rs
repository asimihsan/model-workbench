use model_workbench_protocol::tools::reduction::{
    CheckReducedSafetyToolArguments, InspectReductionToolArguments,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn arguments() -> Value {
    json!({"source":" m\n","scenario":"A","property":"P","work_limit":"5000000"})
}

#[test]
fn omitted_or_empty_classes_keep_the_planning_and_traversal_operations_distinct() {
    let inspect = arguments();
    let parsed: InspectReductionToolArguments = serde_json::from_value(inspect).unwrap();
    assert_eq!(
        serde_json::to_value(parsed.engine_request()).unwrap(),
        json!({"operation":"inspect_reduction","source":" m\n","request":{
            "scenario":"A","property":"P","work_limit":"5000000","classes":[]}})
    );
    let mut input = arguments();
    input["analysis_work_limit"] = json!("0");
    input["classes"] = json!([]);
    let parsed: CheckReducedSafetyToolArguments = serde_json::from_value(input).unwrap();
    assert_eq!(
        serde_json::to_value(parsed.engine_request()).unwrap(),
        json!({"operation":"check_reduced_safety","source":" m\n","request":{
            "scenario":"A","property":"P","work_limit":"5000000","analysis_work_limit":"0","classes":[]}})
    );
}

#[test]
fn tool_class_admission_enforces_structural_and_shared_budget_rules() {
    for (key, bad) in [
        ("classes", Value::Null),
        ("classes", json!([["S", ["a", "b"]]])),
        ("classes", json!([{"sort":"S","members":["a","a"]}])),
        ("classes", json!([{"sort":"S","members":["a"]}])),
        (
            "classes",
            json!([{"sort":"S","members":["a","b"],"extra":true}]),
        ),
        (
            "classes",
            json!([{"sort":"S","members":["a","b"]},{"sort":"S","members":["c","d"]}]),
        ),
        (
            "classes",
            json!([{"sort":"S","members":["a","b".repeat(65_537)]}]),
        ),
        ("analysis_work_limit", Value::Null),
        ("analysis_work_limit", json!("5000001")),
    ] {
        let mut input = arguments();
        input[key] = bad;
        assert!(
            serde_json::from_value::<InspectReductionToolArguments>(input.clone()).is_err(),
            "{key}"
        );
        assert!(
            serde_json::from_value::<CheckReducedSafetyToolArguments>(input).is_err(),
            "{key}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn thirteen_to_eighteen_swaps_have_one_shared_cap(
        first in 5usize..=12,
        total in 13usize..=18,
        reverse in any::<bool>(),
    ) {
        let classes = if reverse { [("Z", total - first), ("A", first)] } else { [("A", first), ("Z", total - first)] };
        let mut request = arguments();
        request["classes"] = json!(classes.map(|(sort, swaps)| {
            json!({"sort":sort,"members":(0..=swaps).map(|i| format!("member{i}")).collect::<Vec<_>>()})
        }));
        let parsed = serde_json::from_value::<CheckReducedSafetyToolArguments>(request.clone());
        prop_assert_eq!(parsed.is_ok(), total <= 16);
        if let Ok(parsed) = parsed {
            let wire = serde_json::to_value(parsed.engine_request()).unwrap();
            prop_assert_eq!(&wire["request"]["classes"], &request["classes"]);
        }
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn tool_schemas_publish_class_member_and_shared_swap_limits() {
    for name in [
        "tool-inspect-reduction-arguments",
        "tool-check-reduced-safety-arguments",
    ] {
        let entry = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        let root: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
        assert_eq!(root["x-workbench-max-reduction-swaps"], 16);
        let classes = &root["properties"]["classes"];
        assert_eq!(classes["minItems"], 0);
        assert_eq!(classes["maxItems"], 16);
        assert_eq!(classes["items"]["additionalProperties"], false);
        let members = &classes["items"]["properties"]["members"];
        assert_eq!(members["minItems"], 2);
        assert_eq!(members["maxItems"], 17);
        assert_eq!(members["uniqueItems"], true);
    }
}
