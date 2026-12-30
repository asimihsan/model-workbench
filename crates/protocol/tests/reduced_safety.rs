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
        ("/check/result/work/analysis", json!("9007199254740993")),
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
fn replay_cutoffs_require_a_reached_state_even_with_no_replay_work() {
    let mut value = report();
    value["check"]["result"]["verdict"] = json!({"kind":"cutoff","reason":"replay"});
    value["check"]["result"]["judgement"] = json!("unresolved");
    assert!(Report::decode(&serde_json::to_vec(&value).unwrap()).is_ok());
    value["check"]["result"]["representatives"] = json!("0");
    value["check"]["result"]["generated_named_edges"] = json!("0");
    assert!(Report::decode(&serde_json::to_vec(&value).unwrap()).is_err());
}

#[test]
fn generated_edges_require_a_reached_state_even_on_a_traversal_cutoff() {
    let mut value = report();
    value["check"]["result"]["verdict"] = json!({"kind":"cutoff","reason":"traversal"});
    value["check"]["result"]["judgement"] = json!("unresolved");
    value["check"]["result"]["representatives"] = json!("0");
    assert!(Report::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    value["check"]["result"]["generated_named_edges"] = json!("0");
    assert!(Report::decode(&serde_json::to_vec(&value).unwrap()).is_ok());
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

#[test]
fn duplicate_members_cannot_support_a_definitive_result() {
    let mut value = report();
    value["request"]["classes"] = json!([{"sort":"Peer","members":["A","A"]}]);
    assert!(Report::decode(&serde_json::to_vec(&value).unwrap()).is_err());
}

#[test]
fn the_swap_allowance_spans_all_classes_even_for_replayed_violations() {
    let mut value = report();
    value["request"]["trace_requested"] = json!(false);
    value["trace"] = Value::Null;
    value["check"]["result"]["verdict"] = json!({"kind":"violation","replayed_steps":"1"});
    value["check"]["result"]["judgement"] = json!("unmet");
    value["check"]["result"]["work"]["replay"] = json!("2");
    for (count, accepted) in [(16, true), (17, false)] {
        let peers: Vec<_> = (0..count).map(|n| format!("P{n}")).collect();
        value["request"]["classes"] = json!([
            {"sort":"Peer","members":peers},
            {"sort":"Role","members":["X","Y"]}
        ]);
        assert_eq!(
            Report::decode(&serde_json::to_vec(&value).unwrap()).is_ok(),
            accepted
        );
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(96))]
    #[test]
    fn accepted_classes_have_distinct_members_and_fit_the_swap_budget(
        first in 2usize..=18, second in 2usize..=6,
        repeat_sort in proptest::bool::ANY, repeat_member in proptest::bool::ANY,
    ) {
        let mut value = report();
        let mut peers: Vec<_> = (0..first).map(|n| format!("P{n}")).collect();
        if repeat_member {
            peers[first - 1] = peers[0].clone();
        }
        let others: Vec<_> = (0..second).map(|n| format!("R{n}")).collect();
        value["request"]["classes"] = json!([
            {"sort":"Peer","members":peers},
            {"sort":if repeat_sort {"Peer"} else {"Role"},"members":others}
        ]);
        let accepted = Report::decode(&serde_json::to_vec(&value).unwrap()).is_ok();
        proptest::prop_assert_eq!(accepted, !repeat_sort && !repeat_member && first + second <= 18);
    }

    #[test]
    fn rejects_impossible_completed_work_across_decimal_boundaries(
        used in proptest::sample::select(vec![0u64, 1, 2, u64::MAX - 1, u64::MAX]),
        analysis in proptest::sample::select(vec![0u64, 1, 2, u64::MAX - 1, u64::MAX]),
        representatives in 0u64..=3,
    ) {
        proptest::prop_assume!(representatives == 0 || used <= analysis);
        let mut value = report();
        value["request"]["work_limit"] = json!(u64::MAX.to_string());
        let result = &mut value["check"]["result"];
        result["representatives"] = json!(representatives.to_string());
        result["generated_named_edges"] = json!("0");
        result["work"]["used"] = json!(used.to_string());
        result["work"]["analysis"] = json!(analysis.to_string());
        proptest::prop_assert!(Report::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    }
}

#[test]
fn binding_evidence_requires_a_requested_strategy_and_consistent_activation() {
    let mut valid = report();
    valid["request"]["classes"] = json!([{"sort":"Role","members":["Viewer","Reader"]}]);
    valid["request"]["binding_strategy"] = json!("membership");
    valid["binding_execution"] = json!({
        "planned_actions":{"enumerate":"0","prefix":"2","membership":"1"},
        "started_groups":{"enumerate":"0","prefix":"20","membership":"10"},
        "candidates":"60","prefix_rejections":"10"
    });
    let accepts = |report: &Value| Report::decode(&serde_json::to_vec(report).unwrap()).is_ok();
    assert!(accepts(&valid));
    for (field, bad) in [
        ("/request/classes", json!([])),
        ("/request/binding_strategy", json!("prefix")),
        ("/binding_execution/planned_actions/membership", json!("0")),
        ("/binding_execution/started_groups/enumerate", json!("1")),
        ("/binding_execution/started_groups/prefix", json!("39")),
        ("/binding_execution/candidates", json!(60)),
        ("/binding_execution/candidates", json!("9007199254740994")),
        ("/binding_execution/prefix_rejections", json!("61")),
    ] {
        let mut wrong = valid.clone();
        *wrong.pointer_mut(field).unwrap() = bad;
        assert!(!accepts(&wrong), "{field}");
    }
    let mut incomplete = valid;
    incomplete
        .as_object_mut()
        .unwrap()
        .remove("binding_execution");
    assert!(!accepts(&incomplete));
    incomplete["check"]["result"]["verdict"] = json!({"kind":"cutoff","reason":"planning"});
    incomplete["check"]["result"]["judgement"] = json!("unresolved");
    incomplete["check"]["result"]["representatives"] = json!("0");
    incomplete["check"]["result"]["generated_named_edges"] = json!("0");
    assert!(accepts(&incomplete));
}
