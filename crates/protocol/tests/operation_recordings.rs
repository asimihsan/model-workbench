use model_workbench_protocol::recording::operations::{OperationMapping, OperationRecordingCheck};
use serde_json::{Value, json};

fn bytes(document: &Value) -> Vec<u8> {
    serde_json::to_vec(document).unwrap()
}

#[test]
fn operation_mapping_requires_a_bounded_inventory_and_explicit_completion() {
    let mut mapping = json!({
        "schema": "model-workbench/operation-mapping/v1",
        "observations": {
            "schema": "model-workbench/observation-mapping/v1",
            "revision": "fixture",
            "fields": [],
            "commands": [{
                "command": "save",
                "parameters": [],
                "alternatives": [{
                    "action": "start",
                    "when": [],
                    "arguments": [],
                    "reply": {"kind": "literal", "value": "ok"}
                }]
            }]
        },
        "operations": [{
            "command": "save",
            "internal": [{"action": "commit", "arguments": []}],
            "internal_steps": 1,
            "complete_when": [{"name": "ready", "value": {"kind": "bool", "value": true}}]
        }]
    });
    assert!(OperationMapping::decode(&bytes(&mapping)).is_ok());
    let control = mapping.clone();
    mapping["schema"] = json!({"model-workbench/operation-mapping/v1":null});
    assert!(OperationMapping::decode(&bytes(&mapping)).is_err());
    mapping = control.clone();
    mapping["observations"]["schema"] = json!({"model-workbench/observation-mapping/v1":null});
    assert!(OperationMapping::decode(&bytes(&mapping)).is_err());
    for (key, value) in [
        ("internal_steps", json!(65)),
        ("complete_when", json!([])),
        ("command", json!("other")),
        ("internal", json!([["commit", []]])),
        (
            "internal",
            json!([{"action":"commit", "arguments":[["r", "request"]]}]),
        ),
    ] {
        mapping = control.clone();
        mapping["operations"][0][key] = value;
        assert!(OperationMapping::decode(&bytes(&mapping)).is_err(), "{key}");
    }
}

#[test]
fn operation_report_requires_exact_monotone_command_boundaries() {
    let mut report = json!({
        "schema": "model-workbench/operation-recording-check/v1",
        "source_sha256": "a".repeat(64),
        "scenario": "S",
        "property": "Safe",
        "instance": {"scope": {}, "bindings": []},
        "implementation_revision": "test-implementation",
        "mapping_revision": "fixture",
        "mapping_sha256": "a".repeat(64),
        "recording_sha256": "a".repeat(64),
        "completion": "complete",
        "work_limit": "100",
        "work": "100",
        "result": {
            "status": "matched",
            "path": {
                "initial": [],
                "steps": [
                    {"action": "start", "arguments": [], "destination": []},
                    {"action": "commit", "arguments": [], "destination": []},
                    {"action": "read", "arguments": [], "destination": []}
                ]
            },
            "command_ends": [2, 3]
        }
    });
    let valid = OperationRecordingCheck::decode(&bytes(&report));
    assert!(valid.is_ok(), "{valid:?}");
    for wrong in [json!([0, 3]), json!([2, 2, 3]), json!([2]), json!([4])] {
        report["result"]["command_ends"] = wrong;
        assert!(OperationRecordingCheck::decode(&bytes(&report)).is_err());
    }
    report["result"]["command_ends"] = json!([2, 3]);
    report["completion"] = json!("interrupted");
    assert!(OperationRecordingCheck::decode(&bytes(&report)).is_err());
}

#[test]
fn version_and_completion_enums_require_strings() {
    let digest = "a".repeat(64);
    let base = json!({
        "schema": "model-workbench/operation-recording-check/v1",
        "source_sha256": digest,
        "scenario": "S",
        "property": "Safe",
        "instance": {"scope": {}, "bindings": []},
        "implementation_revision": "test",
        "mapping_revision": "test",
        "mapping_sha256": digest,
        "recording_sha256": digest,
        "completion": "interrupted",
        "work_limit": "100",
        "work": "50",
        "result": {"status":"unresolved", "step": 1, "reason": "interrupted"}
    });
    assert!(OperationRecordingCheck::decode(&bytes(&base)).is_ok());
    let mut modified = base.clone();
    modified["schema"] = json!({"model-workbench/operation-recording-check/v1":null});
    assert!(OperationRecordingCheck::decode(&bytes(&modified)).is_err());
    modified = base.clone();
    modified["completion"] = json!({"interrupted":null});
    assert!(OperationRecordingCheck::decode(&bytes(&modified)).is_err());
    modified = base;
    modified["result"]["reason"] = json!({"interrupted":null});
    assert!(OperationRecordingCheck::decode(&bytes(&modified)).is_err());
}
