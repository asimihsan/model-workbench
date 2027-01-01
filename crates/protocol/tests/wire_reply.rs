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
