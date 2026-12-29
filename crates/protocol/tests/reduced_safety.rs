use model_workbench_protocol::reduced_safety::Report;
use serde_json::{Value, json};

fn report() -> Value {
    json!({
        "schema": "model-workbench/reduced-safety-check/v1",
        "engine": {"version":"0.1.0", "revision":null},
        "source_sha256": "a".repeat(64),
        "request": {
            "scenario":"Repaired", "property":"AuthorizationSafe",
            "work_limit":"9007199254740993", "classes":[], "trace_requested":true
        },
        "check": {"status":"checked","result":{
            "verdict":{"kind":"holds"},
            "expectation":"holds", "judgement":"met",
            "representatives":"19", "generated_named_edges":"21",
            "work":{"used":"9007199254740993", "analysis":"9007199254740990", "replay":"0"}
        }},
        "trace": {"status":"unavailable"}
    })
}

#[test]
fn reader_preserves_decimal_precision_and_rejects_inconsistent_evidence() {
    let valid = report();
    let bytes = serde_json::to_vec(&valid).unwrap();
    let decoded = Report::decode(&bytes).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), valid);

    for (field, bad) in [
        ("/check/result/work/used", json!("9007199254740994")),
        ("/check/result/work/replay", json!("4")),
        ("/check/result/work/replay", json!("1")),
        ("/check/result/judgement", json!("unresolved")),
        (
            "/check/result/verdict",
            json!({"kind":"cutoff","reason":"dependency_analysis"}),
        ),
        ("/check/result/representatives", json!(19)),
        (
            "/check/result/verdict",
            json!({"kind":"holds","reason":"planning"}),
        ),
        (
            "/trace",
            json!({"status":"unavailable","sha256":"b".repeat(64)}),
        ),
        ("/engine", json!(["0.1.0", null])),
        ("/trace", json!({"status":"saved","sha256":"b".repeat(64)})),
        ("/request/trace_requested", json!(false)),
        ("/source_sha256", Value::Null),
    ] {
        let mut mutated = valid.clone();
        *mutated.pointer_mut(field).unwrap() = bad;
        assert!(
            Report::decode(&serde_json::to_vec(&mutated).unwrap()).is_err(),
            "{field}"
        );
    }
    let duplicate = String::from_utf8(bytes)
        .unwrap()
        .replacen('{', "{\"trace\":null,", 1);
    assert!(Report::decode(duplicate.as_bytes()).is_err());
}

#[test]
fn pre_search_cutoffs_cannot_claim_traversed_states_or_edges() {
    for reason in ["planning", "dependency_analysis"] {
        let mut valid = report();
        let result = &mut valid["check"]["result"];
        result["verdict"] = json!({"kind":"cutoff","reason":reason});
        result["judgement"] = json!("unresolved");
        result["representatives"] = json!("0");
        result["generated_named_edges"] = json!("0");
        assert!(Report::decode(&serde_json::to_vec(&valid).unwrap()).is_ok());

        for field in ["representatives", "generated_named_edges"] {
            let mut mutated = valid.clone();
            mutated["check"]["result"][field] = json!("1");
            assert!(
                Report::decode(&serde_json::to_vec(&mutated).unwrap()).is_err(),
                "{reason} reported nonzero {field}"
            );
        }
    }
}

#[test]
fn reader_requires_completed_replay_evidence_and_accepts_a_zero_step_violation() {
    let mut valid = report();
    valid["request"]["trace_requested"] = json!(false);
    valid["trace"] = Value::Null;
    valid["check"]["result"]["representatives"] = json!("1");
    valid["check"]["result"]["generated_named_edges"] = json!("0");
    valid["check"]["result"]["verdict"] = json!({"kind":"violation","replayed_steps":"0"});
    valid["check"]["result"]["judgement"] = json!("unmet");
    valid["check"]["result"]["work"]["replay"] = json!("1");

    assert!(Report::decode(&serde_json::to_vec(&valid).unwrap()).is_ok());
    let mut no_replay = valid.clone();
    no_replay["check"]["result"]["work"]["replay"] = json!("0");
    assert!(Report::decode(&serde_json::to_vec(&no_replay).unwrap()).is_err());

    valid["check"]["result"]["verdict"]["replayed_steps"] = json!("1");
    valid["check"]["result"]["work"]["replay"] = json!("2");
    assert!(Report::decode(&serde_json::to_vec(&valid).unwrap()).is_err());
}
