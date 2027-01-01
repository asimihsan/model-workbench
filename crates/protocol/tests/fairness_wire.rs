use model_workbench_protocol::wire::fairness::FairnessRequest;
use proptest::prelude::*;
use serde_json::{Value, json};

const COMPARE: &str = r#"{"operation":"compare_fairness","source":"m","scenarios":["z","a"],"property":"P","work_limit":"0"}"#;
const INSPECT: &str = r#"{"operation":"inspect_fairness","source":"m","scenario":"z","property":"P","work_limit":"0"}"#;
const RELAX: &str =
    r#"{"operation":"relax_fairness","source":"m","scenario":"z","property":"P","work_limit":"0"}"#;

#[test]
fn optional_operands_must_be_typed_when_present() {
    let FairnessRequest::CompareFairness(compare) = serde_json::from_str(COMPARE).unwrap() else {
        panic!("expected a fairness comparison");
    };
    assert!(compare.reuse_graph);
    assert!(compare.instance.is_none() && compare.coordinates.is_none());
    let FairnessRequest::RelaxFairness(relax) = serde_json::from_str(RELAX).unwrap() else {
        panic!("expected a fairness relaxation");
    };
    assert!(relax.evidence_row.is_none());

    for input in [COMPARE, INSPECT, RELAX] {
        for (key, value) in [
            ("instance", Value::Null),
            ("instance", json!({})),
            ("work_limit", json!(0)),
            ("work_limit", json!("00")),
            ("unexpected", json!("x")),
        ] {
            let mut request: Value = serde_json::from_str(input).unwrap();
            request[key] = value;
            assert!(
                serde_json::from_value::<FairnessRequest<'_>>(request).is_err(),
                "{key}"
            );
        }
    }

    for (input, key, value) in [
        (COMPARE, "coordinates", Value::Null),
        (COMPARE, "coordinates", json!([[256]])),
        (COMPARE, "reuse_graph", Value::Null),
        (RELAX, "evidence_row", Value::Null),
        (RELAX, "evidence_row", json!(64)),
        (RELAX, "evidence_row", json!("1")),
    ] {
        let mut request: Value = serde_json::from_str(input).unwrap();
        request[key] = value;
        assert!(
            serde_json::from_value::<FairnessRequest<'_>>(request).is_err(),
            "{key}"
        );
    }
}

#[test]
fn pinned_inspection_and_selected_relaxation_keep_the_exact_artifact() {
    let artifact = " { \"bound\": true }\n";
    let mut inspection: Value = serde_json::from_str(INSPECT).unwrap();
    inspection["instance"] = json!(artifact);
    let parsed: FairnessRequest<'_> = serde_json::from_value(inspection.clone()).unwrap();
    assert!(matches!(&parsed, FairnessRequest::InspectFairness(args)
        if args.instance.as_deref() == Some(artifact)));
    assert_eq!(serde_json::to_value(parsed).unwrap(), inspection);

    let mut relaxation: Value = serde_json::from_str(RELAX).unwrap();
    relaxation["instance"] = json!(artifact);
    relaxation["evidence_row"] = json!(63);
    let parsed: FairnessRequest<'_> = serde_json::from_value(relaxation.clone()).unwrap();
    assert!(matches!(&parsed, FairnessRequest::RelaxFairness(args)
        if args.instance.as_deref() == Some(artifact)
            && args.evidence_row.is_some_and(|row| row.get() == 63)));
    assert_eq!(serde_json::to_value(parsed).unwrap(), relaxation);
}

#[test]
fn fairness_records_reject_duplicate_keys_and_positional_forms() {
    let duplicate = INSPECT.replacen(r#""source":"m""#, r#""source":"m","source":"m""#, 1);
    let error = serde_json::from_str::<FairnessRequest<'_>>(&duplicate).unwrap_err();
    assert!(error.to_string().contains("duplicate"));
    let positional = r#"["inspect_fairness","m","z","P","0"]"#;
    let error = serde_json::from_str::<FairnessRequest<'_>>(positional).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("expected a fairness request object")
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn comparison_preserves_explicit_inputs(
        coordinates in prop::collection::vec(prop::collection::vec(any::<u8>(), 1..=4), 2),
        work_limit in prop::sample::select(vec![0, 1, 9_007_199_254_740_993, u64::MAX]),
        reuse_graph in any::<bool>(),
        suffix in "[a-z ]{0,24}",
    ) {
        let mut request: Value = serde_json::from_str(COMPARE).unwrap();
        request["coordinates"] = json!(coordinates);
        request["work_limit"] = json!(work_limit.to_string());
        request["reuse_graph"] = json!(reuse_graph);
        request["instance"] = json!(format!(" {{ \"scope\": \"{suffix}\" }}\n"));
        let parsed: FairnessRequest<'_> = serde_json::from_value(request.clone()).unwrap();
        prop_assert_eq!(serde_json::to_value(parsed).unwrap(), request);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn exported_fairness_schema_models_omission_defaults_and_bounds() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-fairness-request")
        .unwrap();
    let schema: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let branches = schema["oneOf"].as_array().unwrap();
    assert_eq!(branches.len(), 3);
    let branch = |operation: &str| {
        branches
            .iter()
            .find(|branch| branch["properties"]["operation"]["const"] == operation)
            .unwrap()
    };
    for operation in ["compare_fairness", "inspect_fairness", "relax_fairness"] {
        let branch = branch(operation);
        assert_eq!(branch["additionalProperties"], false);
        assert!(
            !branch["required"]
                .as_array()
                .unwrap()
                .contains(&json!("instance"))
        );
        assert_eq!(branch["properties"]["instance"]["type"], "string");
    }
    let compare = &branch("compare_fairness")["properties"];
    assert_eq!(compare["reuse_graph"]["default"], true);
    assert_eq!(compare["coordinates"]["items"]["items"]["format"], "uint8");
    assert_eq!(
        branch("relax_fairness")["properties"]["evidence_row"]["maximum"],
        63
    );
}

#[cfg(feature = "report-schema")]
#[test]
fn fairness_wire_replies_distinguish_families_and_type_comparison_checks() {
    use model_workbench_protocol::schema_catalog::ENTRIES;

    let schema = |name: &str| -> Value {
        let entry = ENTRIES.iter().find(|entry| entry.name == name).unwrap();
        serde_json::from_slice(&entry.bytes().unwrap()).unwrap()
    };
    let request = schema("wire-fairness-request");
    assert_eq!(
        request["x-workbench-presentation-policy"],
        json!({"compare_fairness": true, "inspect_fairness": true, "relax_fairness": true})
    );
    let comparison = schema("wire-fairness-comparison-reply");
    let defs = &comparison["$defs"];
    assert_eq!(defs["Row"]["additionalProperties"], false);
    assert_eq!(defs["CheckResult"]["additionalProperties"], false);
    assert_eq!(
        defs["CheckResult"]["properties"]["verdict"]["$ref"],
        "#/$defs/Verdict"
    );
    assert!(
        defs["Row"]["properties"]["result"]
            .to_string()
            .contains("#/$defs/CheckResult")
    );
    let scenario = &defs["RequestedScenario"];
    assert_eq!(scenario["properties"]["coordinates"]["type"], "array");
    assert!(
        !scenario["required"]
            .as_array()
            .unwrap()
            .contains(&json!("coordinates"))
    );
    let relax = schema("wire-fairness-relaxation-reply");
    let report = &relax["$defs"]["Relaxation"]["oneOf"][0];
    assert_eq!(
        report["properties"]["kind"]["const"],
        "fairness_relaxation_v1"
    );
    assert!(
        !report["required"]
            .as_array()
            .unwrap()
            .contains(&json!("selected_evidence"))
    );
    assert_eq!(
        report["properties"]["selected_evidence"]["$ref"],
        "#/$defs/SelectedEvidence"
    );
    let inspection = schema("wire-fairness-inspection-reply");
    assert_eq!(
        inspection["$defs"]["Assumptions"]["additionalProperties"],
        false
    );
    assert!(
        inspection["$defs"]["Instance"]["properties"]["scope"]["additionalProperties"].is_object()
    );
    assert_eq!(
        inspection["$defs"]["Inspection"]["oneOf"][0]["properties"]["kind"]["const"],
        "fairness_assumptions_v1"
    );
}
