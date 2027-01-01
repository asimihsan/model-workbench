use model_workbench_protocol::wire::bundle::{BundleRequest, SourceBundle, valid_bundle_id};
use proptest::prelude::*;
use serde_json::{Value, json};

fn bundle() -> Value {
    json!({"schema":"model-workbench/source-bundle/v1","sources":[
        {"id":"entry","source":"model M { }\n","requires":["shared"]},
        {"id":"shared","source":"model S { }\n","requires":[]}
    ]})
}

#[test]
fn bundles_reject_positional_records_duplicate_keys_and_alternate_versions() {
    let mut invalid = bundle();
    for schema in [
        Value::Null,
        json!("model-workbench/source-bundle/v2"),
        json!({"V1":null}),
    ] {
        invalid["schema"] = schema;
        assert!(serde_json::from_value::<SourceBundle>(invalid.clone()).is_err());
    }
    invalid = bundle();
    invalid["sources"][0] = json!(["entry", "model M {}", []]);
    assert!(serde_json::from_value::<SourceBundle>(invalid).is_err());
    let raw = bundle()
        .to_string()
        .replacen(r#""id":"entry""#, r#""id":"entry","id":"entry""#, 1);
    let error = serde_json::from_str::<SourceBundle>(&raw).unwrap_err();
    assert!(error.to_string().contains("duplicate"));
    let request = json!({"operation":"resolve_bundle","entry":"entry","bundle":bundle(),"extra":1});
    assert!(serde_json::from_value::<BundleRequest<'_>>(request).is_err());
}

#[test]
fn bundle_identifier_rules_are_ascii_and_bounded() {
    for id in ["entry", "a_b-C0", &"a".repeat(64)] {
        assert!(valid_bundle_id(id), "{id}");
    }
    for id in ["", "a/b", "a\n", "é", &"a".repeat(65)] {
        assert!(!valid_bundle_id(id), "{id}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn portable_bundle_preserves_source_bytes_and_dependency_order(
        comment in "[a-z é🙂]{0,20}",
        reversed in any::<bool>(),
    ) {
        let mut input = bundle();
        let text = format!("model M {{ }}\n// {comment}\n");
        input["sources"][0]["source"] = json!(text);
        input["sources"][0]["requires"] = if reversed { json!(["z","a"]) } else { json!(["a","z"]) };
        let request = json!({"operation":"resolve_bundle","entry":"entry","bundle":input});
        let parsed: BundleRequest<'_> = serde_json::from_value(request.clone()).unwrap();
        let BundleRequest::ResolveBundle(args) = &parsed;
        prop_assert_eq!(args.bundle.sources()[0].source.as_str(), &text);
        prop_assert_eq!(serde_json::to_value(parsed).unwrap(),request);
    }
}

#[cfg(feature = "report-schema")]
#[test]
fn bundle_wire_schema_models_manifest_and_receipt_policy() {
    let schema = |name: &str| -> Value {
        let entry = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        serde_json::from_slice(&entry.bytes().unwrap()).unwrap()
    };
    let request = schema("wire-bundle-request");
    assert_eq!(
        request["x-workbench-presentation-policy"]["resolve_bundle"],
        false
    );
    assert_eq!(
        request["$defs"]["BundleSource"]["additionalProperties"],
        false
    );
    let reply = schema("wire-bundle-reply");
    let branch = &reply["$defs"]["BundleReport"]["oneOf"][0];
    assert_eq!(branch["properties"]["kind"]["const"], "resolved_bundle");
    assert_eq!(branch["additionalProperties"], false);
    assert_eq!(branch["properties"]["source"]["type"], "string");
}
