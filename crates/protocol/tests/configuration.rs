use model_workbench_protocol::configuration::ConfigurationArtifact;
use proptest::prelude::*;

// Handwrite the envelope to keep the input independent of the serializer.
// Digest verification is separate from the shape and order checks here.
fn accepted(kind: &str, keys: &[u32]) -> bool {
    let entries = keys
        .iter()
        .map(|n| {
            let key = format!(r#"{{"kind":"nat","value":{n}}}"#);
            if kind == "map" {
                format!(r#"[{key},{{"kind":"bool","value":true}}]"#)
            } else {
                key
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let digest = "0".repeat(64);
    let raw = format!(
        r#"{{"version":1,"sha256":"{digest}","payload":{{"source_sha256":"{digest}","model":"Test","origin_scenario":"S","instance":{{"scope":{{}},"bindings":[{{"name":"items","value":{{"kind":"{kind}","value":[{entries}]}}}}]}}}}}}"#
    );
    let accepted = ConfigurationArtifact::read_canonical(raw.as_bytes()).is_some();
    let formatted = format!("  {raw}  ");
    assert_eq!(
        ConfigurationArtifact::read(formatted.as_bytes()).is_some(),
        accepted
    );
    assert!(ConfigurationArtifact::read_canonical(formatted.as_bytes()).is_none());
    accepted
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn sets_and_maps_require_strict_order_while_sequences_preserve_input(keys in prop::collection::vec(0u32..100,0..12)) {
        let mut canonical=keys.clone();
        canonical.sort_unstable();
        canonical.dedup();
        for kind in ["map","set"] {
            prop_assert!(accepted(kind,&canonical));
            prop_assert_eq!(accepted(kind,&keys),keys==canonical);
        }
        prop_assert!(accepted("seq",&keys));
    }
}

#[test]
fn order_is_numeric() {
    for kind in ["map", "set"] {
        assert!(accepted(kind, &[2, 10]));
        assert!(!accepted(kind, &[10, 2]));
        assert!(!accepted(kind, &[2, 2]));
    }
}

#[test]
fn saved_scope_preserves_anonymous_ordinals_and_rejects_duplicate_keys() {
    let digest = "0".repeat(64);
    let raw = format!(
        r#"{{"version":1,"sha256":"{digest}","payload":{{"source_sha256":"{digest}","model":"Test","origin_scenario":"S","instance":{{"scope":{{"Key":["@Key#0","@Key#1"]}},"bindings":[{{"name":"k","value":{{"kind":"atom","value":{{"sort":"Key","name":"@Key#1"}}}}}}]}}}}}}"#
    );
    let valid = |s: &str| ConfigurationArtifact::read(s.as_bytes()).is_some();
    assert!(valid(&raw));
    for bad in [
        raw.replace("@Key#0", "@Key#1"),
        raw.replace("@Key#1", "@Key#2"),
        raw.replace("\"version\":1", "\"version\":1,\"version\":1"),
        raw.replace("\"Key\":[", "\"Key\":[],\"Key\":["),
        raw.replace(r#"{"sort":"Key","name":"@Key#1"}"#, r#"["Key","@Key#1"]"#),
    ] {
        assert!(!valid(&bad));
    }
}

#[test]
fn nested_collections_preserve_order_and_per_binding_limits() {
    let digest = "0".repeat(64);
    let leaf = r#"{"kind":"bool","value":false}"#;
    let check = |entry: &str, expected: bool| {
        let raw = format!(
            r#"{{"version":1,"sha256":"{digest}","payload":{{"source_sha256":"{digest}","model":"Test","origin_scenario":"S","instance":{{"scope":{{}},"bindings":[{{"name":"items","value":{entry}}}]}}}}}}"#
        );
        assert_eq!(
            ConfigurationArtifact::read(raw.as_bytes()).is_some(),
            expected
        );
        assert_eq!(
            ConfigurationArtifact::read_canonical(raw.as_bytes()).is_some(),
            expected
        );
    };
    let wrap = |items: &str| format!(r#"{{"kind":"seq","value":[{items}]}}"#);
    check(
        &wrap(
            r#"{"kind":"set","value":[{"kind":"bool","value":true},{"kind":"bool","value":false}]}"#,
        ),
        false,
    );
    let depth32 = (1..32).fold(leaf.to_owned(), |value, _| wrap(&value));
    check(&depth32, true);
    check(&wrap(&depth32), false);
    check(&wrap(&vec![leaf; 4095].join(",")), true);
    check(&wrap(&vec![leaf; 4096].join(",")), false);
}
