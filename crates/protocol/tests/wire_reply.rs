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

#[test]
fn check_request_preserves_default_options_and_exact_decimal_limits() {
    use model_workbench_protocol::{
        WorkUnits,
        check::v2::{ExecutionMode, GenerationMode},
        wire::check::CheckRequest,
    };
    let input = json!({"operation":"check","source":"m","scenario":"S","property":"P"});
    let CheckRequest::Check(ordinary) = serde_json::from_value(input.clone()).unwrap() else {
        panic!("expected ordinary check");
    };
    assert!(ordinary.options.work_limit.is_none());
    assert_eq!(ordinary.options.execution, ExecutionMode::Auto);
    assert_eq!(ordinary.options.generation, GenerationMode::Auto);
    assert!(!ordinary.include_trace && !ordinary.include_instance);
    for limit in [0, 1, u32::MAX.into(), u64::MAX] {
        let mut row = input.clone();
        row["options"] = json!({"work_limit": limit.to_string()});
        let decoded: CheckRequest<'_> = serde_json::from_value(row).unwrap();
        let value = serde_json::to_value(&decoded).unwrap();
        assert_eq!(value["options"]["work_limit"], limit.to_string());
        let CheckRequest::Check(ordinary) = decoded else {
            panic!("expected ordinary check");
        };
        assert_eq!(ordinary.options.work_limit, Some(WorkUnits(limit)));
    }
}

#[test]
fn check_request_rejects_positional_records_and_ambiguous_policy_fields() {
    use model_workbench_protocol::wire::check::CheckRequest;

    let input = json!({"operation":"check_verified","source":"m","scenario":"S","property":"P","solver":"auto"});
    for (name, value) in [
        ("options", json!(null)),
        ("options", json!([null, "auto", "auto", null])),
        ("options", json!({"symmetry":[["k"]]})),
        ("options", json!({"generation":{"auto":null}})),
        ("options", json!({"execution":{"auto":null}})),
        ("options", json!({"work_limit":"18446744073709551616"})),
        ("options", json!({"work_limit":"001"})),
        ("options", json!({"work_limit":1})),
        ("solver", json!({"auto":null})),
        ("instance", json!(null)),
    ] {
        let mut invalid = input.clone();
        invalid[name] = value;
        assert!(
            serde_json::from_value::<CheckRequest<'_>>(invalid.clone()).is_err(),
            "{invalid}"
        );
    }
    assert!(serde_json::from_str::<CheckRequest<'_>>(
        r#"{"operation":"check","source":"m","scenario":"S","property":"P","options":{"work_limit":"1","work_limit":"0"}}"#,
    ).is_err());
}

#[cfg(feature = "report-schema")]
#[test]
fn check_request_schema_keeps_branch_specific_options_and_canonical_work() {
    let root = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-check-request")
        .unwrap();
    let schema: Value = serde_json::from_slice(&root.bytes().unwrap()).unwrap();
    assert_eq!(
        schema["x-workbench-presentation-policy"],
        json!({"check": ["include_trace", "include_instance"], "check_pinned": false, "check_verified": true}),
    );
    let options = &schema["$defs"]["CheckOptions"];
    assert_eq!(options["type"], "object");
    assert_eq!(options["additionalProperties"], false);
    let work = &schema["$defs"]["WorkUnits"];
    assert_eq!(work["type"], "string");
    let pattern = work["pattern"].as_str().unwrap();
    assert!(pattern.starts_with("^(0|") && pattern.contains(&u64::MAX.to_string()));

    let branches = schema["oneOf"].as_array().unwrap();
    assert_eq!(branches.len(), 3);
    for (branch, operation) in branches
        .iter()
        .zip(["check", "check_pinned", "check_verified"])
    {
        let properties = &branch["properties"];
        let required = branch["required"].as_array().unwrap();
        assert_eq!(branch["type"], "object");
        assert_eq!(branch["additionalProperties"], false);
        assert_eq!(properties["operation"]["const"], operation);
        assert!(required.contains(&json!("source")));
        assert!(!required.contains(&json!("options")));
        assert_eq!(properties["options"]["$ref"], "#/$defs/CheckOptions");
        assert_eq!(
            properties.get("include_trace").is_some(),
            operation == "check"
        );
        assert_eq!(
            properties.get("include_instance").is_some(),
            operation == "check"
        );
        assert_eq!(
            required.contains(&json!("instance")),
            operation == "check_pinned"
        );
        assert_eq!(
            required.contains(&json!("solver")),
            operation == "check_verified"
        );
        if operation != "check" {
            assert_eq!(properties["instance"]["type"], "string");
        }
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn verified_reply_schema_requires_report_artifact_fields_and_names_the_result() {
    let root = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-verified-check-reply")
        .unwrap();
    let schema: Value = serde_json::from_slice(&root.bytes().unwrap()).unwrap();
    let success = &schema["anyOf"][0]["properties"];
    assert_eq!(success["ok"]["const"], true);
    let reference = success["report"]["$ref"].as_str().unwrap();
    let report = schema
        .pointer(reference.strip_prefix('#').unwrap())
        .unwrap();
    let required = report["required"].as_array().unwrap();
    assert_eq!(report["additionalProperties"], false);
    for key in ["kind", "result", "instance_artifact", "trace"] {
        assert!(required.contains(&json!(key)), "missing {key}");
    }
    for key in ["pin_sha256", "canonical_keys"] {
        assert!(report["properties"].get(key).is_some());
        assert!(
            !required.contains(&json!(key)),
            "unexpected mandatory {key}"
        );
    }
    assert_eq!(report["properties"]["pin_sha256"]["type"], "string");
    assert_eq!(report["properties"]["canonical_keys"]["type"], "array");
    for key in ["instance_artifact", "trace"] {
        assert_eq!(report["properties"][key]["type"], json!(["string", "null"]));
    }
    assert_eq!(
        report["properties"]["result"]["$ref"],
        "#/$defs/CheckResultV2"
    );
}

#[cfg(feature = "report-schema")]
#[test]
fn ordinary_reply_schema_closes_all_four_presentation_modes() {
    let root = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "wire-ordinary-check-reply")
        .unwrap();
    let schema: Value = serde_json::from_slice(&root.bytes().unwrap()).unwrap();
    let resolve = |node: &Value| {
        schema
            .pointer(node["$ref"].as_str().unwrap().strip_prefix('#').unwrap())
            .unwrap()
    };
    let report = resolve(&schema["anyOf"][0]["properties"]["report"]);
    let shapes = report["anyOf"].as_array().unwrap();
    assert_eq!(shapes.len(), 4);
    for (index, branch) in shapes.iter().enumerate() {
        let branch = resolve(branch);
        assert_eq!(branch["additionalProperties"], false);
        for field in ["selection", "stats", "execution"] {
            let nested = resolve(&branch["properties"][field]);
            assert_eq!(nested["additionalProperties"], false, "{index}: {field}");
        }
        let required = branch["required"].as_array().unwrap();
        for (field, included) in [
            ("source_sha256", index != 0),
            ("instance", index == 0),
            ("instance_artifact", index != 1),
            ("instance_sha256", index >= 2),
            ("trace", index != 2),
            ("trace_sha256", index == 1 || index == 3),
        ] {
            assert_eq!(
                branch["properties"].get(field).is_some(),
                included,
                "{index}: {field}"
            );
            assert_eq!(
                required.contains(&json!(field)),
                included,
                "{index}: {field}"
            );
        }
        for field in [
            "instance_artifact",
            "instance_sha256",
            "trace",
            "trace_sha256",
        ] {
            if let Some(value) = branch["properties"].get(field) {
                assert_eq!(value["type"], json!(["string", "null"]));
            }
        }
    }
}
