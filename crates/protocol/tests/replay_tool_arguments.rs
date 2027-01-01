use model_workbench_protocol::{
    WorkUnits,
    diagram::DiagramDetail,
    tools::replay::{ReplayDiagramToolArguments, ReplayToolArguments, ShortenLoopToolArguments},
    wire::replay::ReplayRequest,
};
use serde_json::{Value, json};

fn input() -> Value {
    json!({"source":"m","trace":" {\"trace\":[ 1 ]}\n","work_limit":"5"})
}

#[test]
fn replay_admits_only_paid_explanations_and_preserves_the_supplied_trace() {
    let sample = input();
    let plain: ReplayToolArguments = serde_json::from_value(sample.clone()).unwrap();
    let ReplayRequest::Replay(plain) = plain.engine_request() else {
        panic!("expected replay");
    };
    assert_eq!(plain.trace, sample["trace"].as_str().unwrap());
    assert_eq!(plain.work_limit, Some(WorkUnits(5)));
    assert!(!plain.explain_fairness);
    assert!(plain.guard_work_limit.is_none());
    let mut detailed = sample.clone();
    detailed["explain_fairness"] = json!(true);
    let detailed: ReplayToolArguments = serde_json::from_value(detailed).unwrap();
    let ReplayRequest::Replay(detailed) = detailed.engine_request() else {
        panic!("expected replay");
    };
    assert!(detailed.explain_fairness);
    assert!(detailed.guard_work_limit.is_none());
    for flag in [None, Some(false), Some(true)] {
        let mut draft = sample.clone();
        if let Some(flag) = flag {
            draft["explain_fairness"] = json!(flag);
        }
        draft["guard_work_limit"] = json!("0");
        let decoded = serde_json::from_value::<ReplayToolArguments>(draft);
        if flag == Some(true) {
            let args = decoded.unwrap();
            let ReplayRequest::Replay(request) = args.engine_request() else {
                panic!("expected replay");
            };
            assert!(request.explain_fairness);
            assert_eq!(request.guard_work_limit, Some(WorkUnits(0)));
        } else {
            assert!(decoded.is_err());
        }
    }
}

#[test]
fn related_tool_roots_reject_out_of_scope_arguments_and_nulls() {
    for (key, value) in [
        ("guard_work_limit", json!(null)),
        ("explain_fairness", json!(null)),
        ("trace", json!(" ")),
        ("work_limit", json!("5000001")),
        ("detail", json!("full")),
    ] {
        let mut args = input();
        args[key] = value;
        assert!(serde_json::from_value::<ReplayToolArguments>(args).is_err());
    }
    for detail in [json!(null), json!("summary"), json!(["full"])] {
        let mut args = input();
        args["detail"] = detail;
        assert!(serde_json::from_value::<ReplayDiagramToolArguments>(args.clone()).is_err());
        assert!(serde_json::from_value::<ShortenLoopToolArguments>(args).is_err());
    }
    for malformed in [
        r#"["m","t","1"]"#,
        r#"{"source":"m","trace":"t","trace":"other","work_limit":"1"}"#,
    ] {
        assert!(serde_json::from_str::<ReplayToolArguments>(malformed).is_err());
        assert!(serde_json::from_str::<ReplayDiagramToolArguments>(malformed).is_err());
        assert!(serde_json::from_str::<ShortenLoopToolArguments>(malformed).is_err());
    }
    let mut args = input();
    let diagram = serde_json::from_value::<ReplayDiagramToolArguments>(args.clone()).unwrap();
    let ReplayRequest::ReplayDiagram(diagram) = diagram.engine_request() else {
        panic!("expected replay diagram");
    };
    assert_eq!(diagram.detail, DiagramDetail::Explained);
    let mut full = args.clone();
    full["detail"] = json!("full");
    let full: ReplayDiagramToolArguments = serde_json::from_value(full).unwrap();
    let ReplayRequest::ReplayDiagram(full) = full.engine_request() else {
        panic!("expected replay diagram");
    };
    assert_eq!(full.detail, DiagramDetail::Full);
    let shortening = serde_json::from_value::<ShortenLoopToolArguments>(args.clone()).unwrap();
    let ReplayRequest::ShortenLoop(shortening) = shortening.engine_request() else {
        panic!("expected shortening");
    };
    assert_eq!(shortening.work_limit, WorkUnits(5));
    assert_eq!(shortening.trace, args["trace"].as_str().unwrap());
    args["explain_fairness"] = json!(true);
    assert!(serde_json::from_value::<ShortenLoopToolArguments>(args).is_err());
}

#[test]
fn the_trace_limit_counts_utf8_bytes_in_each_tool() {
    let exact = "🙂".repeat(262_144);
    for (trace, accepted) in [(exact.clone(), true), (exact + "x", false)] {
        let mut input = input();
        input["trace"] = json!(trace);
        assert_eq!(
            serde_json::from_value::<ReplayToolArguments>(input.clone()).is_ok(),
            accepted
        );
        assert_eq!(
            serde_json::from_value::<ReplayDiagramToolArguments>(input.clone()).is_ok(),
            accepted
        );
        assert_eq!(
            serde_json::from_value::<ShortenLoopToolArguments>(input).is_ok(),
            accepted
        );
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn public_replay_roots_advertise_closed_bounded_arguments() {
    for (tool, fields) in [
        ("replay", &["explain_fairness", "guard_work_limit"][..]),
        ("replay-diagram", &["detail"][..]),
        ("shorten-loop", &[][..]),
    ] {
        let name = format!("tool-{tool}-arguments");
        let root = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        let schema: Value = serde_json::from_slice(&root.bytes().unwrap()).unwrap();
        assert_eq!(schema["required"], json!(["source", "trace", "work_limit"]));
        assert_eq!(schema["additionalProperties"], false);
        let properties = schema["properties"].as_object().unwrap();
        assert_eq!(properties.len(), 3 + fields.len());
        assert_eq!(properties["trace"]["maxLength"], 1_048_576);
        assert_eq!(properties["trace"]["minLength"], 1);
        for field in fields {
            assert!(properties.contains_key(*field));
        }
    }
}
