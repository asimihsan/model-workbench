use model_workbench_protocol::{
    check::v2::DiagnosticKind,
    wire::{OutputBytesCutoff, WireDiagnostic, WireError, WireReply, WireSpan},
};
use serde_json::{Value, json};

#[test]
fn reply_flags_and_reserved_cutoff_shape_round_trip() {
    let report = WireReply::success(json!({"kind":"sample"}));
    let diagnostic = WireReply::<Value>::failure(WireError::Diagnostic(WireDiagnostic {
        kind: DiagnosticKind::Cutoff,
        message: "reached the work allowance".into(),
        span: Some(WireSpan { start: 4, end: 8 }),
    }));
    let overflow = WireReply::<Value>::failure(WireError::OutputBytes(OutputBytesCutoff::new(
        "encoded reply exceeds the limit",
    )));
    for (reply, expected) in [
        (report, json!({"ok":true,"report":{"kind":"sample"}})),
        (
            diagnostic,
            json!({"ok":false,"error":{"kind":"cutoff","message":"reached the work allowance","span":{"start":4,"end":8}}}),
        ),
        (
            overflow,
            json!({"ok":false,"error":{"kind":"cutoff","limit":"output_bytes","message":"encoded reply exceeds the limit","span":null}}),
        ),
    ] {
        assert_eq!(serde_json::to_string(&reply).unwrap(), expected.to_string());
        assert_eq!(
            serde_json::from_value::<WireReply<Value>>(expected).unwrap(),
            reply
        );
    }
}

#[test]
fn wrong_status_and_non_output_diagnostics_cannot_claim_the_output_limit() {
    for invalid in [
        json!({"ok":false,"report":{}}),
        json!({"ok":true,"error":{"kind":"input","message":"x","span":null}}),
        json!({"ok":false,"error":{"kind":"input","message":"x","limit":"output_bytes","span":null}}),
        json!({"ok":false,"error":{"kind":"cutoff","message":"x","limit":"other","span":null}}),
        json!({"ok":false,"error":["cutoff","output_bytes","x",null]}),
        json!({"ok":false,"error":{"kind":"cutoff","message":"x","limit":{"output_bytes":null},"span":null}}),
        json!({"ok":false,"error":{"kind":{"cutoff":null},"message":"x","limit":"output_bytes","span":null}}),
        json!({"ok":false,"error":{"kind":"cutoff","message":"x","span":[8,4]}}),
        json!({"ok":false,"error":{"kind":"cutoff","message":"x"}}),
        json!({"ok":false,"error":{"kind":"cutoff","message":"x","span":{"start":"4","end":"8"}}}),
    ] {
        assert!(
            serde_json::from_value::<WireReply<Value>>(invalid.clone()).is_err(),
            "{invalid}"
        );
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn wire_reply_schema_keeps_boolean_discriminants() {
    let schema = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-reply")
        .unwrap()
        .bytes()
        .unwrap();
    let schema: Value = serde_json::from_slice(&schema).unwrap();
    let branches = schema["anyOf"].as_array().unwrap();
    assert_eq!(branches.len(), 2);
    assert_eq!(branches[0]["properties"]["ok"]["const"], true);
    assert_eq!(branches[1]["properties"]["ok"]["const"], false);
    assert_eq!(branches[0]["additionalProperties"], false);
    assert_eq!(branches[1]["additionalProperties"], false);
}

#[cfg(feature = "report-schema")]
#[test]
fn shared_safety_reply_schema_uses_the_concrete_bounded_rows() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-study-safety-batch-v1")
        .unwrap();
    let schema: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    fn resolve<'a>(schema: &'a Value, node: &'a Value) -> &'a Value {
        node["$ref"].as_str().map_or(node, |reference| {
            schema
                .pointer(reference.strip_prefix('#').unwrap())
                .unwrap()
        })
    }
    let success = &schema["anyOf"][0];
    let report = resolve(&schema, &success["properties"]["report"]);
    let rows = &report["properties"]["rows"];
    assert_eq!(rows["minItems"], 1);
    assert_eq!(rows["maxItems"], 8);
    let row = resolve(&schema, &rows["items"]);
    assert_eq!(row["additionalProperties"], false);
    let required = row["required"].as_array().unwrap();
    for field in ["query", "check", "trace"] {
        assert!(
            required.contains(&json!(field)),
            "missing required row field {field}"
        );
    }
    assert!(row["properties"].get("instance_artifact").is_some());
    assert!(!required.contains(&json!("instance_artifact")));
}

#[test]
fn shared_batch_requests_require_record_filters_and_a_string_solver() {
    use model_workbench_protocol::check::v2::{SolverMode, StudyBatchRequest};

    let valid = json!({"operation":"study_safety_batch","source":"m","filters":{
        "scenarios":[],"properties":[]},"share_safety":true});
    let StudyBatchRequest::StudySafetyBatch(request) =
        serde_json::from_value(valid.clone()).unwrap();
    assert_eq!(request.solver, SolverMode::Exhaustive);
    assert!(!request.include_instances);
    assert!(request.work_limit.is_none());
    for (key, value) in [
        ("filters", json!([[], []])),
        ("solver", json!({"auto":null})),
    ] {
        let mut invalid = valid.clone();
        invalid[key] = value;
        assert!(
            serde_json::from_value::<StudyBatchRequest>(invalid.clone()).is_err(),
            "{invalid}"
        );
    }
    assert!(
        serde_json::from_value::<StudyBatchRequest>(json!(["study_safety_batch", "m", {"scenarios":[],"properties":[]}, true, false, "auto", "0"])).is_err()
    );
}

#[test]
fn describe_request_accepts_only_named_records() {
    use model_workbench_protocol::wire::describe::DescribeRequest;

    for valid in [
        r#"{"operation":"describe","source":"m"}"#,
        r#"{"operation":"describe","source":"m","include_variables":false,"filters":{"scenarios":[],"properties":[]}}"#,
    ] {
        let request: DescribeRequest<'_> = serde_json::from_str(valid).unwrap();
        assert_eq!(
            serde_json::to_value(request).unwrap(),
            json!({"operation":"describe","source":"m"})
        );
    }
    for invalid in [
        r#"["describe", "m"]"#,
        r#"{"operation":"check","source":"m"}"#,
        r#"{"operation":"describe","source":"m","include_variables":null}"#,
        r#"{"operation":"describe","source":"m","filters":[[],[]]}"#,
        r#"{"operation":"describe","source":"m","filters":null}"#,
        r#"{"operation":"describe","source":"m","filters":{"scenarios":[],"properties":[],"scenarios":[]}}"#,
        r#"{"operation":"describe","source":"m","source":"other"}"#,
    ] {
        assert!(
            serde_json::from_str::<DescribeRequest<'_>>(invalid).is_err(),
            "{invalid}"
        );
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn describe_schema_roots_export_the_directional_contract() {
    use model_workbench_protocol::schema_catalog::ENTRIES;

    let export = |name| {
        let root = ENTRIES.iter().find(|entry| entry.name == name).unwrap();
        serde_json::from_slice::<Value>(&root.bytes().unwrap()).unwrap()
    };
    let request = export("wire-describe-request");
    assert_eq!(
        request["x-workbench-presentation-flags"],
        json!(["include_fairness_groups", "include_reduction_choices"]),
    );
    let request = request["oneOf"]
        .as_array()
        .map_or(&request, |branches| &branches[0]);
    assert_eq!(request["type"], "object");
    assert_eq!(request["properties"]["operation"]["const"], "describe");
    assert!(
        request["required"]
            .as_array()
            .unwrap()
            .contains(&json!("source"))
    );
    assert!(
        !request["required"]
            .as_array()
            .unwrap()
            .contains(&json!("filters"))
    );
    assert_eq!(request["additionalProperties"], false);

    let reply = export("wire-describe-reply");
    let success = &reply["anyOf"][0];
    assert_eq!(success["properties"]["ok"]["const"], true);
    let reference = success["properties"]["report"]["$ref"].as_str().unwrap();
    let report = reply.pointer(reference.strip_prefix('#').unwrap()).unwrap();
    assert_eq!(report["additionalProperties"], false);
    assert_eq!(report["required"], json!(["kind", "description"]));
    for field in [
        "fairness_groups",
        "locations",
        "reduction_choices",
        "selection",
        "variables",
    ] {
        assert!(report["properties"].get(field).is_some(), "{field}");
    }
}
