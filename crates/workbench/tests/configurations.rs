use model_workbench::{
    DiagnosticKind, INSTANCE_BYTE_LIMIT, Outcome, check, check_instance, decode_instance,
    encode_instance, prepare,
};
use proptest::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const SOURCE: &str = "model M {
 const enabled: Bool
 var done: Bool
 init { done == false }
 action finish() when enabled { done := true }
 predicate Any = true
 invariant Safe = not done
 scenario S {}
 scenario T {}
 scenario Fixed { bind enabled = true }
 find instance Any in S
 check Safe in T
 check Safe in Fixed
}";
fn saved() -> (model_workbench::Document, Vec<u8>) {
    let doc = prepare(SOURCE).unwrap();
    let report = check(&doc, "S", "Any", None).unwrap();
    let bytes = encode_instance(&report).unwrap();
    (doc, bytes)
}
fn changed(bytes: &[u8], change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value: Value = serde_json::from_slice(bytes).unwrap();
    change(&mut value);
    // Hash the payload in its typed serialization order, as specified by artifact v1.
    let payload = &value["payload"];
    let canonical = format!(
        "{{\"source_sha256\":{},\"model\":{},\"origin_scenario\":{},\"instance\":{{\"scope\":{},\"bindings\":{}}}}}",
        payload["source_sha256"],
        payload["model"],
        payload["origin_scenario"],
        payload["instance"]["scope"],
        payload["instance"]["bindings"]
    );
    value["sha256"] = json!(lower_hex(&Sha256::digest(canonical)));
    serde_json::to_vec(&value).unwrap()
}
#[test]
fn source_bound_configuration_crosses_compatible_scenarios() {
    let (doc, bytes) = saved();
    let pin = decode_instance(&doc, &bytes).unwrap();
    assert_eq!(
        check_instance(&doc, "T", "Safe", &pin, None)
            .unwrap()
            .outcome,
        Outcome::Holds
    );
    assert!(check_instance(&doc, "Fixed", "Safe", &pin, None).is_err());
    assert_eq!(
        decode_instance(&prepare(&(SOURCE.to_owned() + "\n")).unwrap(), &bytes)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input
    );
    let roundtrip = check_instance(&doc, "S", "Any", &pin, None).unwrap();
    assert_eq!(encode_instance(&roundtrip).unwrap(), bytes);
}
#[test]
fn configuration_rejects_corruption_duplicate_unknown_and_positional_records() {
    let (doc, bytes) = saved();
    let mut json: Value = serde_json::from_slice(&bytes).unwrap();
    json["sha256"] = json!("wrong");
    assert!(decode_instance(&doc, &serde_json::to_vec(&json).unwrap()).is_err());
    for bytes in [
        changed(&bytes, |v| {
            v["version"] = json!(2);
        }),
        changed(&bytes, |v| {
            v["extra"] = json!(true);
        }),
        changed(&bytes, |v| {
            v["payload"]["model"] = json!("Other");
        }),
        changed(&bytes, |v| {
            v["payload"]["instance"]["bindings"][0] =
                json!(["enabled", {"kind":"bool","value":false}]);
        }),
        changed(&bytes, |v| {
            let b = v["payload"]["instance"]["bindings"][0].clone();
            v["payload"]["instance"]["bindings"]
                .as_array_mut()
                .unwrap()
                .push(b);
        }),
    ] {
        assert!(decode_instance(&doc, &bytes).is_err());
    }
    let text = String::from_utf8(bytes).unwrap();
    for needle in ["\"version\":1", "\"scope\":{}", "\"name\":\"enabled\""] {
        let repeated = format!("{needle},{needle}");
        assert!(decode_instance(&doc, text.replacen(needle, &repeated, 1).as_bytes()).is_err());
    }
    assert_eq!(
        decode_instance(&doc, &vec![b' '; INSTANCE_BYTE_LIMIT + 1])
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff
    );
}
#[test]
fn encoder_enforces_output_limit() {
    let doc = prepare(SOURCE).unwrap();
    let mut report = check(&doc, "S", "Any", None).unwrap();
    report.instance.as_mut().unwrap().bindings[0].name = "x".repeat(INSTANCE_BYTE_LIMIT);
    assert_eq!(
        encode_instance(&report).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
}
proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, .. ProptestConfig::default() })]
    #[test]
    fn boolean_pins_round_trip(value in any::<bool>()) {
        let source=SOURCE.replace("scenario S {}",&format!("scenario S {{ bind enabled = {value} }}"));
        let doc=prepare(&source).unwrap();
        let report=check(&doc,"S","Any",None).unwrap();
        let bytes=encode_instance(&report).unwrap();
        prop_assert_eq!(decode_instance(&doc,&bytes).unwrap(),report.instance.unwrap());
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, .. ProptestConfig::default() })]
    #[test]
    fn generated_sequence_values_round_trip(values in prop::collection::vec(any::<bool>(), 0..9)) {
        let literal=values.iter().map(bool::to_string).collect::<Vec<_>>().join(",");
        let source=format!("model SeqConfig {{ const values: Seq<Bool,8> predicate Any = true scenario S {{ bind values = [{literal}] }} find instance Any in S }}");
        let doc=prepare(&source).unwrap();
        let report=check(&doc,"S","Any",None).unwrap();
        let bytes=encode_instance(&report).unwrap();
        let decoded=decode_instance(&doc,&bytes).unwrap();
        prop_assert_eq!(&decoded,report.instance.as_ref().unwrap());
        prop_assert_eq!(check_instance(&doc,"S","Any",&decoded,None).unwrap().outcome,Outcome::InstanceFound);
    }
}

/// Lowercase hexadecimal for digest bytes; `sha2` 0.11 outputs no longer implement `LowerHex`.
fn lower_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}
