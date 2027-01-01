use model_workbench_protocol::tools::{MODEL_SOURCE_BYTE_LIMIT, describe::DescribeToolArguments};
use serde_json::json;

#[test]
fn describe_admits_only_public_arguments_and_adds_variables_at_the_engine_boundary() {
    for invalid in [
        r#"["model", true]"#,
        r#"{"source":"m","include_action_locations":null}"#,
        r#"{"source":"m","include_variables":true}"#,
        r#"{"source":"m","include_fairness_groups":"false"}"#,
        r#"{"source":"m","source":"n"}"#,
        r#"{"source":"\ud800"}"#,
        r#"{"source":"\ufeff \u00a0"}"#,
    ] {
        assert!(
            serde_json::from_str::<DescribeToolArguments>(invalid).is_err(),
            "{invalid}"
        );
    }

    let args: DescribeToolArguments = serde_json::from_str(
        r#"{"source":"m","include_action_locations":false,"include_fairness_groups":true}"#,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(args.engine_request()).unwrap(),
        json!({"operation":"describe","source":"m","include_variables":true,"include_fairness_groups":true}),
    );
}

#[test]
fn describe_source_limit_counts_utf8_bytes_and_keeps_browser_whitespace_semantics() {
    let fits = "🙂".repeat(MODEL_SOURCE_BYTE_LIMIT / 4);
    assert_eq!(fits.len(), MODEL_SOURCE_BYTE_LIMIT);
    for (source, accepted) in [
        (fits.clone(), true),
        (fits + "x", false),
        ("\u{0085}".into(), true),
        ("\u{FEFF}".into(), false),
    ] {
        let input = json!({"source":source});
        assert_eq!(
            serde_json::from_value::<DescribeToolArguments>(input).is_ok(),
            accepted
        );
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn describe_registration_root_is_closed_with_optional_nonnullable_flags() {
    let root = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|root| root.name == "tool-describe-arguments")
        .unwrap();
    let schema: serde_json::Value = serde_json::from_slice(&root.bytes().unwrap()).unwrap();
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["required"], json!(["source"]));
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["properties"]["source"]["maxLength"],
        MODEL_SOURCE_BYTE_LIMIT
    );
    assert_eq!(schema["properties"]["source"]["minLength"], 1);
    for name in [
        "include_action_locations",
        "include_fairness_groups",
        "include_reduction_choices",
    ] {
        assert_eq!(schema["properties"][name]["type"], "boolean");
    }
}
