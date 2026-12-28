use model_workbench_protocol::{
    WorkUnits,
    proof_replay::{Report, Status},
};
use serde_json::{Value, json};

fn receipt() -> Value {
    json!({
        "schema": "model-workbench/structural-proof-replay/v1",
        "engine": {"version": "0.1.0", "revision": null},
        "source_sha256": "a".repeat(64),
        "proof_sha256": "b".repeat(64),
        "scenario": "Repair",
        "property": "Valid",
        "phase": "facts",
        "work_limit": u64::MAX.to_string(),
        "work": ((1_u64 << 53) + 1).to_string(),
        "status": "verified",
        "diagnostic": null,
    })
}

fn decode(value: &Value) -> Result<Report<'static>, serde_json::Error> {
    Report::decode(&serde_json::to_vec(value).unwrap())
}

#[test]
fn reads_exact_work_and_rejects_unbound_or_ambiguous_receipts() {
    let valid = receipt();
    let report = decode(&valid).unwrap();
    assert_eq!(report.status, Status::Verified);
    assert_eq!(report.work_limit, WorkUnits(u64::MAX));
    assert_eq!(report.work, Some(WorkUnits((1_u64 << 53) + 1)));

    for (field, value) in [
        (
            "schema",
            json!("model-workbench/structural-proof-replay/v2"),
        ),
        ("phase", json!("both")),
        ("work", json!(9_007_199_254_740_993_u64)),
        ("work", json!("00")),
        ("work", json!("0")),
        ("source_sha256", json!("A".repeat(64))),
        ("proof_sha256", json!("123")),
        ("engine", json!(["0.1.0", null])),
        ("engine", json!({"version": "0.1.0"})),
    ] {
        let mut altered = valid.clone();
        altered[field] = value;
        assert!(decode(&altered).is_err(), "accepted {field}");
    }
    let duplicate = format!("{{\"status\":\"unverified\",{}", &valid.to_string()[1..]);
    assert!(Report::decode(duplicate.as_bytes()).is_err());
}

#[test]
fn accepts_an_unverified_receipt_with_partial_input_identity_and_no_work() {
    let mut partial = receipt();
    partial["proof_sha256"] = Value::Null;
    partial["work"] = Value::Null;
    partial["status"] = json!("unverified");
    partial["diagnostic"] = json!({"kind": "input", "message": "Proof missing", "span": null});
    assert_eq!(decode(&partial).unwrap().status, Status::Unverified);
    for diagnostic in [
        json!(["input", "Proof missing", null]),
        json!({"kind": "input", "message": "Proof missing", "span": ["0", "1"]}),
        json!({"kind": "input", "message": "Proof missing"}),
    ] {
        let mut malformed = partial.clone();
        malformed["diagnostic"] = diagnostic;
        assert!(decode(&malformed).is_err());
    }
    partial.as_object_mut().unwrap().remove("work");
    assert!(decode(&partial).is_err());
}

#[test]
fn matches_the_historical_wire_layout() {
    // Forgejo published run 930, structural-proofs artifact 3946594.
    let archived = include_str!("fixtures/proof-replay-v1.json");
    let report = Report::decode(archived.as_bytes()).unwrap();
    assert_eq!(report.status, Status::Verified);
    assert_eq!(report.work, Some(WorkUnits(172)));
    let value = serde_json::to_value(report).unwrap();
    assert_eq!(format!("{value}\n"), archived);
}
