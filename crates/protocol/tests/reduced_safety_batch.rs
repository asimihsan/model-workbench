use model_workbench_protocol::reduced_safety_batch::{BatchWriter, Envelope};
use serde_json::{Value, json};

fn fixture() -> Value {
    let query = json!({"scenario":"S","property":"Safe","kind":"invariant","expectation":"holds"});
    json!({
        "schema":"model-workbench/reduced-safety-batch/v1",
        "engine":{"version":"0.1.0","revision":null},
        "model":"Example",
        "source_sha256":"a".repeat(64),
        "diagnostic":null,
        "request": {
            "work_limit_scope":"per_query","work_limit":"50","classes":[],"share_safety":false,
            "save_traces":true, "selection":{
                "filters":{"scenarios":["S"],"properties":["Safe"]},
                "declared":[query.clone()], "missing_combinations":"0"
            }
        },
        "rows":[{
            "query":query,
            "check":{"status":"checked","result":{
                "verdict":{"kind":"holds"},"expectation":"holds","judgement":"met",
                "representatives":"6","generated_named_edges":"10",
                "work":{"used":"41","analysis":"8","replay":"0"}
            }},
            "trace":{"status":"unavailable"}
        }],
        "totals":{
            "queries":"1","completed":"1","passed":"1","failed":"0","cutoffs":"0",
            "diagnostics":"0","no_admissible_configuration":"0"
        }
    })
}

#[test]
fn streamed_report_matches_the_typed_envelope_and_binds_each_result() {
    let valid = fixture();
    let envelope = Envelope::decode(&serde_json::to_vec(&valid).unwrap()).unwrap();
    let mut writer = BatchWriter::begin(Vec::new(), &envelope.header).unwrap();
    writer.write_row(&envelope.rows[0]).unwrap();
    writer.flush().unwrap();
    let streamed = writer.finish(&envelope.totals).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&streamed).unwrap(), valid);

    for (field, bad) in [
        ("/totals/completed", json!("0")),
        ("/request/work_limit", json!("40")),
        ("/request/share_safety", json!(true)),
        ("/rows/0/check/result/work/analysis", json!("41")),
        ("/rows/0/query/property", json!("Another")),
        ("/rows/0/check/result/expectation", json!("violation")),
        (
            "/rows/0/trace",
            json!({"status":"saved","sha256":"a".repeat(64)}),
        ),
    ] {
        let mut mutated = valid.clone();
        *mutated.pointer_mut(field).unwrap() = bad;
        if field == "/request/share_safety" {
            mutated["request"]["classes"] = json!([{"sort":"Peer","members":["A","B"]}]);
        }
        assert!(
            Envelope::decode(&serde_json::to_vec(&mutated).unwrap()).is_err(),
            "{field}"
        );
    }
}

#[test]
fn cutoff_does_not_count_as_a_completed_or_passing_row() {
    let mut cutoff = fixture();
    let result = &mut cutoff["rows"][0]["check"]["result"];
    result["verdict"] = json!({"kind":"cutoff","reason":"planning"});
    result["judgement"] = json!("unresolved");
    result["representatives"] = json!("0");
    result["generated_named_edges"] = json!("0");
    assert!(Envelope::decode(&serde_json::to_vec(&cutoff).unwrap()).is_err());

    cutoff["totals"]["completed"] = json!("0");
    cutoff["totals"]["passed"] = json!("0");
    cutoff["totals"]["cutoffs"] = json!("1");
    assert!(Envelope::decode(&serde_json::to_vec(&cutoff).unwrap()).is_ok());
}

#[test]
fn unstarted_reports_cannot_claim_a_prepared_selection_or_reverse_a_span() {
    let mut unstarted = fixture();
    unstarted["rows"] = json!([]);
    unstarted["totals"] = json!({
        "queries":null, "completed":"0", "passed":"0", "failed":"0", "cutoffs":"0",
        "diagnostics":"0", "no_admissible_configuration":"0"
    });
    unstarted["diagnostic"] = json!({"kind":"input","message":"unknown query","span":null});
    assert!(Envelope::decode(&serde_json::to_vec(&unstarted).unwrap()).is_err());
    unstarted["model"] = Value::Null;
    unstarted["request"]["selection"] = Value::Null;
    assert!(Envelope::decode(&serde_json::to_vec(&unstarted).unwrap()).is_ok());
    unstarted["diagnostic"]["span"] = json!({"start":"4","end":"2"});
    assert!(Envelope::decode(&serde_json::to_vec(&unstarted).unwrap()).is_err());
}

#[test]
fn rows_cannot_claim_a_reversed_diagnostic_span() {
    let mut declined = fixture();
    declined["rows"][0]["check"] = json!({
        "status":"error",
        "diagnostic":{"kind":"unsupported", "message":"not a state invariant", "span":{"start":"4","end":"2"}}
    });
    declined["totals"]["completed"] = json!("0");
    declined["totals"]["passed"] = json!("0");
    declined["totals"]["diagnostics"] = json!("1");
    assert!(Envelope::decode(&serde_json::to_vec(&declined).unwrap()).is_err());
    declined["rows"][0]["check"]["diagnostic"]["span"]["end"] = json!("8");
    assert!(Envelope::decode(&serde_json::to_vec(&declined).unwrap()).is_ok());
}

#[test]
fn a_late_invalid_class_can_survive_planning_cutoff_but_cannot_support_a_verdict() {
    let mut value = fixture();
    value["request"]["classes"] = json!([
        {"sort":"Peer","members":["A","B"]},
        {"sort":"Role","members":["X","X"]}
    ]);
    assert!(Envelope::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    value["request"]["work_limit"] = json!("1");
    let result = &mut value["rows"][0]["check"]["result"];
    result["work"] = json!({"used":"1","analysis":"1","replay":"0"});
    result["verdict"] = json!({"kind":"cutoff","reason":"planning"});
    result["judgement"] = json!("unresolved");
    result["representatives"] = json!("0");
    result["generated_named_edges"] = json!("0");
    value["totals"]["completed"] = json!("0");
    value["totals"]["passed"] = json!("0");
    value["totals"]["cutoffs"] = json!("1");
    assert!(Envelope::decode(&serde_json::to_vec(&value).unwrap()).is_ok());
    value["rows"][0]["check"]["result"]["verdict"]["reason"] = json!("traversal");
    assert!(Envelope::decode(&serde_json::to_vec(&value).unwrap()).is_err());
}

#[test]
fn indexed_batch_evidence_is_bound_to_each_row_and_its_work() {
    let mut valid = fixture();
    valid["request"]["classes"] = json!([{"sort":"Peer","members":["A","B"]}]);
    valid["request"]["binding_strategy"] = json!("membership");
    valid["rows"][0]["binding_execution"] = json!({
        "planned_actions":{"enumerate":"0","prefix":"1","membership":"1"},
        "started_groups":{"enumerate":"0","prefix":"6","membership":"6"},
        "candidates":"20","prefix_rejections":"4"
    });
    let decode = |value: &Value| Envelope::decode(&serde_json::to_vec(value).unwrap());
    let envelope = decode(&valid).unwrap();
    let mut writer = BatchWriter::begin(Vec::new(), &envelope.header).unwrap();
    writer.write_row(&envelope.rows[0]).unwrap();
    let streamed = writer.finish(&envelope.totals).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&streamed).unwrap(), valid);

    for (field, bad) in [
        ("/request/classes", json!([])),
        ("/request/share_safety", json!(true)),
        ("/request/binding_strategy", json!("prefix")),
        ("/rows/0/binding_execution/candidates", json!("42")),
        (
            "/rows/0/binding_execution/started_groups/membership",
            json!("7"),
        ),
    ] {
        let mut wrong = valid.clone();
        *wrong.pointer_mut(field).unwrap() = bad;
        assert!(decode(&wrong).is_err(), "{field}");
    }
    valid["rows"][0]
        .as_object_mut()
        .unwrap()
        .remove("binding_execution");
    assert!(decode(&valid).is_err());
}
