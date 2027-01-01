use model_workbench_protocol::tools::bundle::ResolveBundleToolArguments;
use serde_json::{Value, json};

#[test]
fn bundle_tool_preserves_exact_artifact_text_until_the_engine_reads_it() {
    let text = " { \"schema\": \"duplicate\", \"schema\": \"exact\", \"unicode\": \"🙂\" }\n";
    let request = json!({"entry":"a_b-C0","bundle":text});
    let parsed: ResolveBundleToolArguments = serde_json::from_value(request.clone()).unwrap();
    assert_eq!(parsed.entry(), "a_b-C0");
    assert_eq!(parsed.bundle_text(), text);
    assert_eq!(serde_json::to_value(parsed).unwrap(), request);
}

#[test]
fn invalid_entry_lengths_and_artifact_bytes_are_rejected() {
    let request = json!({"entry":"a".repeat(64),"bundle":"🙂".repeat(524288)});
    assert!(serde_json::from_value::<ResolveBundleToolArguments>(request).is_ok());
    for (entry, bundle) in [
        (json!("a".repeat(65)), json!("{}")),
        (json!("a\n"), json!("{}")),
        (json!("a/b"), json!("{}")),
        (json!("a"), json!("🙂".repeat(524289))),
        (json!("a"), Value::Null),
        (json!("a"), json!(" ")),
    ] {
        assert!(
            serde_json::from_value::<ResolveBundleToolArguments>(
                json!({"entry":entry,"bundle":bundle})
            )
            .is_err()
        );
    }
}

#[test]
fn bundle_tool_rejects_duplicate_keys_and_non_named_fields() {
    for raw in [
        r#"["app","{}"]"#,
        r#"{"entry":"app","entry":"second","bundle":"{}"}"#,
        r#"{"entry":"app","bundle":"{}","source":"model"}"#,
    ] {
        assert!(
            serde_json::from_str::<ResolveBundleToolArguments>(raw).is_err(),
            "{raw}"
        );
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn bundle_registration_root_advertises_id_and_exact_artifact_bounds() {
    let entry = model_workbench_protocol::schema_catalog::ENTRIES
        .iter()
        .find(|entry| entry.name == "tool-resolve-bundle-arguments")
        .unwrap();
    let root: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let fields = &root["properties"];
    assert_eq!(root["required"], json!(["entry", "bundle"]));
    assert_eq!(root["additionalProperties"], false);
    assert_eq!(fields["entry"]["maxLength"], 64);
    assert_eq!(fields["bundle"]["maxLength"], 2097152);
}
