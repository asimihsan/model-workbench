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

mod verified {
    use super::*;
    use model_workbench_protocol::{
        tools::verified_check::VerifiedCheckToolArguments, wire::check::CheckRequest,
    };

    fn fixture() -> serde_json::Value {
        json!({
            "source": "m", "scenario": "S", "property": "P", "solver": "auto", "work_limit": "25",
        })
    }

    #[test]
    fn verified_check_uses_the_typed_engine_request_and_preserves_instance_bytes() {
        for instance in [None, Some("{\"key\": [ 1, 2 ]}\n")] {
            let mut input = fixture();
            if let Some(instance) = instance {
                input["instance"] = json!(instance);
            }
            let args: VerifiedCheckToolArguments = serde_json::from_value(input).unwrap();
            let request = args.engine_request();
            let CheckRequest::CheckVerified(fields) = &request else {
                panic!("expected verified check request");
            };
            assert_eq!(fields.instance.as_deref(), instance);
            assert_eq!(fields.options.work_limit.unwrap().0, 25);
            assert_eq!(
                serde_json::to_value(&request).unwrap()["operation"],
                "check_verified"
            );
        }
    }

    #[test]
    fn verified_check_rejects_invalid_fields_and_duplicate_keys() {
        for (name, value) in [
            ("solver", json!(0)),
            ("solver", json!("unknown")),
            ("work_limit", json!(0)),
            ("work_limit", json!("-1")),
            ("work_limit", json!("01")),
            ("work_limit", json!("25\n")),
            ("work_limit", json!("5000001")),
            ("instance", json!(null)),
            ("instance", json!(" ")),
            ("instance", json!({})),
            ("source", json!("\u{FEFF}")),
            ("scenario", json!("\u{00A0}")),
            ("property", json!("")),
            ("options", json!({})),
        ] {
            let mut input = fixture();
            input[name] = value;
            assert!(
                serde_json::from_value::<VerifiedCheckToolArguments>(input.clone()).is_err(),
                "{input}"
            );
        }
        for name in ["source", "scenario", "property", "solver", "work_limit"] {
            let mut input = fixture();
            input.as_object_mut().unwrap().remove(name);
            assert!(
                serde_json::from_value::<VerifiedCheckToolArguments>(input).is_err(),
                "{name}"
            );
        }
        assert!(serde_json::from_str::<VerifiedCheckToolArguments>(
            r#"{"source":"m","scenario":"S","scenario":"T","property":"P","solver":"auto","work_limit":"1"}"#
        ).is_err());
    }

    #[test]
    fn verified_check_accepts_boundary_work_and_counts_utf8_bytes() {
        for allowance in ["0", "999999", "4000000", "5000000"] {
            let mut input = fixture();
            input["work_limit"] = json!(allowance);
            assert!(
                serde_json::from_value::<VerifiedCheckToolArguments>(input).is_ok(),
                "{allowance}"
            );
        }
        for (name, limit) in [
            ("source", MODEL_SOURCE_BYTE_LIMIT),
            ("scenario", 65_536),
            ("property", 65_536),
            ("instance", 1_048_576),
        ] {
            let text = "🙂".repeat(limit / 4);
            let mut input = fixture();
            input[name] = json!(text);
            assert!(
                serde_json::from_value::<VerifiedCheckToolArguments>(input.clone()).is_ok(),
                "{name}"
            );
            input[name] = json!(text + "x");
            assert!(
                serde_json::from_value::<VerifiedCheckToolArguments>(input).is_err(),
                "{name}"
            );
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config::with_cases(32))]
        #[test]
        fn admits_exactly_canonical_work_within_the_budget(
            amount in 4_999_980u64..=5_000_020,
            leading_zero in proptest::bool::ANY,
        ) {
            let mut input = fixture();
            input["work_limit"] = json!(if leading_zero { format!("0{amount}") } else { amount.to_string() });
            proptest::prop_assert_eq!(
                serde_json::from_value::<VerifiedCheckToolArguments>(input).is_ok(),
                amount <= 5_000_000 && !leading_zero,
            );
        }
    }

    #[cfg(feature = "report-schema")]
    #[test]
    fn verified_check_schema_is_closed_with_bounded_fields() {
        let root = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|root| root.name == "tool-verified-check-arguments")
            .unwrap();
        let schema: serde_json::Value = serde_json::from_slice(&root.bytes().unwrap()).unwrap();
        let properties = &schema["properties"];
        assert_eq!(
            schema["required"],
            json!(["source", "scenario", "property", "solver", "work_limit"])
        );
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(properties["instance"]["type"], "string");
        assert_eq!(properties["instance"]["maxLength"], 1_048_576);
        assert_eq!(
            properties["solver"]["enum"],
            json!(["auto", "exhaustive", "owned"])
        );
        assert!(
            properties["work_limit"]["pattern"]
                .as_str()
                .unwrap()
                .contains("5000000")
        );
    }
}
