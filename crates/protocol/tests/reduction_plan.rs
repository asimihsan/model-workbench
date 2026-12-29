use model_workbench_protocol::reduction_plan::{Decision, Report};
use serde_json::{Value, json};

fn fixture() -> Value {
    json!({
        "schema": "model-workbench/reduction-plan/v1",
        "engine": {"version": "0.1.0", "revision": null},
        "source_sha256": "f".repeat(64),
        "request": {
            "scenario": "Fixed",
            "property": "Reflexive",
            "work_limit": "9007199254740993",
            "classes": [{"sort": "Peer", "members": ["B", "C"]}]
        },
        "decision": {
            "status": "ready",
            "required_state": ["peer"],
            "omitted_state": ["scratch"]
        },
        "work": "9007199254740993"
    })
}

#[test]
fn plan_roundtrips_without_claiming_a_safety_verdict() {
    let valid = fixture();
    let report = Report::decode(&serde_json::to_vec(&valid).unwrap()).unwrap();
    assert!(matches!(report.decision, Decision::Ready { .. }));
    assert_eq!(serde_json::to_value(report).unwrap(), valid);

    for (path, bad) in [
        ("/source_sha256", Value::Null),
        ("/work", json!("9007199254740994")),
        ("/work", json!("0")),
        (
            "/request/classes",
            json!([{"sort":"Peer","members":["B","B"]}]),
        ),
        ("/request/classes", json!([{"sort":"Peer","members":["B"]}])),
        (
            "/request/classes",
            json!([
                {"sort":"Peer","members":["A","B"]},
                {"sort":"Peer","members":["B","C"]}
            ]),
        ),
        (
            "/request/classes",
            json!([
                {"sort":"Peer","members": (0..17).map(|index| format!("P{index}")).collect::<Vec<_>>()},
                {"sort":"Role","members":["A","B"]}
            ]),
        ),
        ("/decision/omitted_state", json!(["peer"])),
        ("/decision/required_state", json!([""])),
        (
            "/decision",
            json!({"status":"no_admissible_configuration","verdict":"holds"}),
        ),
        ("/decision", json!({"status":"cutoff","phase":"traversal"})),
    ] {
        let mut mutated = valid.clone();
        *mutated.pointer_mut(path).unwrap() = bad;
        assert!(
            Report::decode(&serde_json::to_vec(&mutated).unwrap()).is_err(),
            "{path}"
        );
    }
}

#[test]
fn a_decline_can_explain_the_original_malformed_class() {
    let mut declined = fixture();
    declined["request"]["classes"] = json!([{"sort": "Peer", "members": ["B"]}]);
    declined["decision"] =
        json!({"status": "declined", "reason": "symmetry_class", "detail": null});
    assert!(Report::decode(&serde_json::to_vec(&declined).unwrap()).is_ok());
}

#[test]
fn reader_rejects_duplicate_keys() {
    let valid = serde_json::to_string(&fixture()).unwrap();
    let duplicate = valid.replacen('{', "{\"work\":\"0\",", 1);
    assert!(Report::decode(duplicate.as_bytes()).is_err());
}
