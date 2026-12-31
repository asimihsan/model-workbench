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
    ConfigurationArtifact::read_canonical(raw.as_bytes()).is_some()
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
