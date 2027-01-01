use model_workbench_protocol::{WorkUnits, diagram::DiagramDetail, wire::replay::ReplayRequest};
use serde_json::json;

#[test]
fn replay_paths_keep_exact_text_and_distinct_default_options() {
    let trace = " {\"trace\": [ 1, 2 ]}\n";
    let decode = |input| serde_json::from_value::<ReplayRequest>(input).unwrap();
    let ReplayRequest::Replay(replay) = decode(json!({
        "operation":"replay", "source":"model", "trace":trace,
        "work_limit":null, "guard_work_limit":null,
    })) else {
        panic!("expected replay");
    };
    assert_eq!(replay.trace, trace);
    assert!(replay.work_limit.is_none());
    assert!(replay.guard_work_limit.is_none());
    assert!(!replay.explain_fairness);

    let ReplayRequest::ReplayDiagram(diagram) = decode(json!({
        "operation":"replay_diagram", "source":"model", "trace":trace,
    })) else {
        panic!("expected diagram");
    };
    assert_eq!(diagram.detail, DiagramDetail::Explained);
    assert!(diagram.work_limit.is_none());

    let ReplayRequest::ShortenLoop(shorten) = decode(json!({
        "operation":"shorten_loop", "source":"model", "trace":trace, "work_limit":"0",
    })) else {
        panic!("expected loop shortening");
    };
    assert_eq!(shorten.work_limit, WorkUnits(0));
}

#[test]
fn replay_requests_reject_option_drift_and_noncanonical_work() {
    for request in [
        r#"["replay","model","trace"]"#,
        r#"{"operation":"replay","source":"m","trace":"t","work_limit":0}"#,
        r#"{"operation":"replay","source":"m","trace":"t","work_limit":"01"}"#,
        r#"{"operation":"replay","source":"m","trace":"t","guard_work_limit":"1\n"}"#,
        r#"{"operation":"replay","source":"m","trace":"a","trace":"b"}"#,
        r#"{"operation":"replay","source":"m","trace":"t","explain_fairness":null}"#,
        r#"{"operation":"replay","source":"m","trace":"t","detail":"full"}"#,
        r#"{"operation":"replay_diagram","source":"m","trace":"t","detail":null}"#,
        r#"{"operation":"replay_diagram","source":"m","trace":"t","detail":["full"]}"#,
        r#"{"operation":"replay_diagram","source":"m","trace":"t","explain_fairness":true}"#,
        r#"{"operation":"shorten_loop","source":"m","trace":"t"}"#,
        r#"{"operation":"shorten_loop","source":"m","trace":"t","work_limit":null}"#,
    ] {
        assert!(
            serde_json::from_str::<ReplayRequest>(request).is_err(),
            "{request}"
        );
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]
    #[test]
    fn canonical_u64_allowance_survives_replay_request_round_trip(
        units in proptest::num::u64::ANY,
        full in proptest::bool::ANY,
    ) {
        let detail = if full { DiagramDetail::Full } else { DiagramDetail::Explained };
        let input = json!({
            "operation":"replay_diagram", "source":"m", "trace":"t",
            "work_limit":units.to_string(), "detail":detail,
        });
        let request: ReplayRequest = serde_json::from_value(input.clone()).unwrap();
        proptest::prop_assert_eq!(serde_json::to_value(request).unwrap(), input);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn replay_schema_closes_each_tagged_branch_and_names_its_limits() {
    let root = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-replay-request")
        .unwrap();
    let schema: serde_json::Value = serde_json::from_slice(&root.bytes().unwrap()).unwrap();
    let branches = schema["oneOf"].as_array().unwrap();
    assert_eq!(branches.len(), 3);
    for (branch, operation) in branches
        .iter()
        .zip(["replay", "replay_diagram", "shorten_loop"])
    {
        assert_eq!(branch["properties"]["operation"]["const"], operation);
        assert_eq!(branch["additionalProperties"], false);
        let required = branch["required"].as_array().unwrap();
        for key in ["operation", "source", "trace"] {
            assert!(required.iter().any(|value| value == key));
        }
        assert_eq!(
            required.iter().any(|value| value == "work_limit"),
            operation == "shorten_loop"
        );
        let work_limit = &branch["properties"]["work_limit"];
        if operation == "shorten_loop" {
            assert_eq!(work_limit["$ref"], "#/$defs/WorkUnits");
        } else {
            let choices = work_limit["anyOf"].as_array().unwrap();
            assert!(choices.iter().any(|schema| schema["type"] == "null"));
            assert!(
                choices
                    .iter()
                    .any(|schema| schema["$ref"] == "#/$defs/WorkUnits")
            );
        }
    }
    let detail = schema["$defs"]["DiagramDetail"]["oneOf"]
        .as_array()
        .unwrap();
    assert_eq!(
        detail
            .iter()
            .map(|variant| &variant["const"])
            .collect::<Vec<_>>(),
        vec!["explained", "full"]
    );
}

#[cfg(feature = "report-schema")]
#[test]
fn replay_reply_schemas_distinguish_explained_finite_and_loop_replays() {
    let exported = |name| {
        let root = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&root.bytes().unwrap()).unwrap()
    };
    let request = exported("wire-replay-request");
    assert_eq!(
        request["x-workbench-presentation-policy"],
        json!({
            "replay":["explain_fairness"],"replay_diagram":true,"shorten_loop":true
        })
    );
    let replay = exported("wire-replay-reply");
    assert_eq!(
        replay["$defs"]["SelectionInfo"]["additionalProperties"],
        false
    );
    assert_eq!(
        replay["$defs"]["Range_of_uint"]["additionalProperties"],
        false
    );
    assert_eq!(
        exported("wire-replay-diagram-reply")["$defs"]["SelectionInfo"]["additionalProperties"],
        false
    );
    assert!(
        replay["$defs"]["SelectionInfo"]["properties"]["scope"]["additionalProperties"].is_object()
    );
    let variants = replay["$defs"]["ReplayReport"]["anyOf"].as_array().unwrap();
    assert_eq!(variants.len(), 3);
    let finite = &variants[1];
    let looped = &variants[2];
    assert_eq!(finite["properties"]["fairness"]["type"], "null");
    assert_eq!(finite["properties"]["lasso"]["type"], "null");
    assert_eq!(finite["additionalProperties"], false);
    assert_eq!(looped["additionalProperties"], false);
    for field in ["fairness", "disabling_edges", "lasso"] {
        assert!(
            looped["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == field)
        );
    }
    assert!(
        !looped["required"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "guards")
    );
    assert_eq!(looped["properties"]["guards"]["$ref"], "#/$defs/Guards");
    for (name, kind) in [
        ("wire-replay-diagram-reply", "replay_diagram_v1"),
        ("wire-shorten-loop-reply", "loop_shortening_v1"),
    ] {
        assert!(exported(name).to_string().contains(kind));
    }
}
