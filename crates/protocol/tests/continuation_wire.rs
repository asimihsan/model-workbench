use model_workbench_protocol::wire::continuation::{ContinuationCommand, ContinuationRequest};
use proptest::prelude::*;
use serde_json::{Value, json};

fn input() -> Value {
    json!({"operation":"continuation","source":"m","scenario":"A","property":"P",
        "instance":" { \"x\": 1 }\n","trace":" { \"prefix\": true }\n","through":0,
        "command":{"kind":"choices","limit":0},"work_limit":"0"})
}

#[test]
fn continuation_accepts_zero_and_enforces_the_choice_limit() {
    for limit in [0, 64] {
        let mut request = input();
        request["command"]["limit"] = json!(limit);
        let parsed = serde_json::from_value::<ContinuationRequest<'_>>(request.clone()).unwrap();
        assert!(matches!(&parsed, ContinuationRequest::Continuation(args)
            if matches!(&args.command, ContinuationCommand::Choices { limit: actual } if *actual == limit)));
        assert_eq!(serde_json::to_value(parsed).unwrap(), request);
    }
    for limit in [json!(65), json!(-1), json!("1"), Value::Null] {
        let mut request = input();
        request["command"]["limit"] = limit;
        assert!(serde_json::from_value::<ContinuationRequest<'_>>(request).is_err());
    }
}

#[test]
fn malformed_records_cannot_select_a_step() {
    for command in [
        json!(["choices", 0]),
        json!({"kind":"choices","limit":0,"selected":null}),
        json!({"kind":"check","selected":["go",[],[]]}),
        json!({"kind":"check","selected":{"action":"go","arguments":[["n",{"kind":"nat","value":0}]],"destination":[]}}),
        json!({"kind":"check","selected":{"action":"go","arguments":[],"destination":[{"name":"n","value":{"kind":"atom","value":["A","a"]}}]}}),
    ] {
        let mut request = input();
        request["command"] = command;
        assert!(serde_json::from_value::<ContinuationRequest<'_>>(request).is_err());
    }
    let repeated = input()
        .to_string()
        .replacen(r#""limit":0"#, r#""limit":0,"limit":1"#, 1);
    let error = serde_json::from_str::<ContinuationRequest<'_>>(&repeated).unwrap_err();
    assert!(error.to_string().contains("duplicate"));
}

#[test]
fn absent_or_explicit_null_work_means_the_default() {
    let mut request = input();
    request["work_limit"] = Value::Null;
    let parsed = serde_json::from_value::<ContinuationRequest<'_>>(request.clone()).unwrap();
    request.as_object_mut().unwrap().remove("work_limit");
    assert_eq!(serde_json::to_value(parsed).unwrap(), request);
    for value in [json!(0), json!("00"), json!("18446744073709551616")] {
        request["work_limit"] = value;
        assert!(serde_json::from_value::<ContinuationRequest<'_>>(request.clone()).is_err());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn checking_preserves_the_typed_step_and_exact_artifacts(
        action in "[a-z]{1,12}",
        through in prop::sample::select(vec![0u32,1,u32::MAX]),
        value in any::<bool>(),
        work in prop::sample::select(vec![0,9_007_199_254_740_993,u64::MAX]),
    ) {
        let mut request = input();
        request["through"] = json!(through);
        request["work_limit"] = json!(work.to_string());
        request["command"] = json!({"kind":"check","selected":{
            "action":action,"arguments":[{"name":"n","value":{"kind":"bool","value":value}}],
            "destination":[{"name":"ready","value":{"kind":"bool","value":!value}}]
        }});
        let parsed = serde_json::from_value::<ContinuationRequest<'_>>(request.clone()).unwrap();
        prop_assert_eq!(serde_json::to_value(parsed).unwrap(), request);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn exported_request_uses_a_bounded_limit_and_typed_selected_step() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-continuation-request")
        .unwrap();
    let root: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let defs = &root["$defs"];
    let commands = &defs["ContinuationCommand"]["oneOf"];
    assert_eq!(commands[0]["properties"]["limit"]["maximum"], 64);
    assert_eq!(commands[0]["additionalProperties"], false);
    assert_eq!(
        commands[1]["properties"]["selected"]["$ref"],
        "#/$defs/Step"
    );
    assert_eq!(defs["Step"]["additionalProperties"], false);
}

#[cfg(feature = "report-schema")]
#[test]
fn reply_schema_preserves_the_choice_cap_and_only_fair_failure_has_a_trace() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-continuation-reply")
        .unwrap();
    let root: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let branches = root["$defs"]["ContinuationReport"]["oneOf"]
        .as_array()
        .unwrap();
    assert_eq!(branches.len(), 7);
    assert_eq!(branches[0]["properties"]["choices"]["maxItems"], 64);
    let expected = [
        ("disabled", "null"),
        ("not_yet_triggered", "null"),
        ("discharged", "null"),
        ("no_fair_failure", "null"),
        ("fair_failure", "string"),
        ("cutoff", "null"),
    ];
    for (branch, (outcome, trace_type)) in branches[1..].iter().zip(expected) {
        assert_eq!(branch["properties"]["outcome"]["const"], outcome);
        assert_eq!(branch["properties"]["failure_trace"]["type"], trace_type);
        assert_eq!(branch["properties"]["selected"]["$ref"], "#/$defs/Step");
        assert_eq!(branch["additionalProperties"], false);
        assert!(branch.get("unevaluatedProperties").is_none());
        assert!(
            branch["required"]
                .as_array()
                .unwrap()
                .contains(&json!("failure_trace"))
        );
    }
}
