use model_workbench_protocol::quality::v3::{
    ProbeStatus, QualityReport, QualityWriter, ReportSchema,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn report() -> Value {
    json!({
        "schema":"model-workbench/quality/v3",
        "engine":{"version":"0.1.0","revision":null},
        "source_sha256":"a".repeat(64),
        "status":"cutoff", "work":"12", "work_limit":"12", "work_is_lower_bound":false,
        "probes":[
            {
                "id":"first", "kind":"branch", "scenario":"S", "property":"Safe", "status":"cutoff",
                "evidence":{
                    "work":"12","work_is_lower_bound":false,
                    "selection":{"model":"M","scenario":"S","property":"Safe","scope":{},"bindings":[]},
                    "result":{"verdict":"cutoff","states":"3"},
                    "branches":{"start":1,"end":5,"arm_count":2,"entered_arms":[0],"exhaustive":false}
                },
                "diagnostic":{"kind":"cutoff","message":"Work limit reached","span":null},
                "expect":{"kind":"holds_with_visited_arms","arms":[0,1]},
                "judgement":"unresolved","reason":"cutoff"
            },
            {
                "id":"second", "kind":"trigger", "scenario":"S", "property":"Progress", "status":"unstarted",
                "evidence":null, "diagnostic":null,
                "expect":null, "judgement":null, "reason":null
            }
        ],
    })
}

fn read(value: &Value) -> Result<QualityReport, serde_json::Error> {
    QualityReport::decode(value.to_string().as_bytes())
}

fn complete_standard_report(kind: &str, observation: Value) -> Value {
    let mut evidence = json!({
        "finding":"unknown", "work":"2", "work_is_lower_bound":false,
        "selection":{"model":"M","scenario":"S","property":"Progress","scope":{},"bindings":[]},
    });
    evidence
        .as_object_mut()
        .unwrap()
        .extend(observation.as_object().unwrap().clone());
    json!({
        "schema":"model-workbench/quality/v1",
        "engine":{"version":"0.1.0","revision":null},
        "source_sha256":"a".repeat(64),
        "status":"complete", "work":"2", "work_limit":"20", "work_is_lower_bound":false,
        "probes":[{
            "id":"question", "kind":kind, "scenario":"S", "property":"Progress",
            "status":"complete", "evidence":evidence, "diagnostic":null
        }],
    })
}

#[test]
fn a_complete_action_scan_requires_exhaustion() {
    let mut data = complete_standard_report(
        "actions",
        json!({
            "action_activity":{
                "exhaustive":true, "initialized_instances":"1",
                "rows":[{"action":"deliver","named":"1","changing":"1","finding":"changing"}]
            }
        }),
    );
    assert!(read(&data).is_ok());
    let mut with_result = data.clone();
    with_result["probes"][0]["evidence"]["result"] =
        json!({"verdict":"holds","states":"1","named_edges":"1","has_witness":false});
    assert!(
        read(&with_result).is_err(),
        "action scan carried a check result"
    );
    data["probes"][0]["evidence"]["action_activity"]["exhaustive"] = json!(false);
    assert!(read(&data).is_err());
    data["status"] = json!("cutoff");
    data["probes"][0]["status"] = json!("cutoff");
    data["probes"][0]["diagnostic"] =
        json!({"kind":"cutoff","message":"Work limit reached","span":null});
    assert!(
        read(&data).is_ok(),
        "a cutoff preserves positive observations"
    );
}

#[test]
fn a_complete_trigger_probe_requires_a_completed_temporal_verdict() {
    let mut data = complete_standard_report(
        "trigger",
        json!({
            "finding":"trigger_present",
            "result":{"verdict":"violation","states":"1","named_edges":"0","has_witness":true},
            "trigger_coverage":{
                "status":"observed","exhaustive":false,"admissible_instances":"1","initialized_instances":"1",
                "responses":[{"no_trigger":"0","immediate":"0","pending":"1","pending_seeds":"1"}]
            }
        }),
    );
    assert!(
        read(&data).is_ok(),
        "a valid violation can end coverage early"
    );
    data["probes"][0]["evidence"]["result"]["verdict"] = json!("cutoff");
    data["probes"][0]["evidence"]["result"]["has_witness"] = json!(false);
    assert!(read(&data).is_err());
    data["probes"][0]["evidence"]["result"]["verdict"] = json!("holds");
    assert!(read(&data).is_err());
    data["probes"][0]["evidence"]["trigger_coverage"]["exhaustive"] = json!(true);
    assert!(read(&data).is_ok());
}

#[test]
fn trigger_result_matches_probe_status_and_witness_availability() {
    let mut report = complete_standard_report(
        "trigger",
        json!({
            "finding":"trigger_present",
            "result":{"verdict":"violation","states":"1","named_edges":"0","has_witness":true},
            "trigger_coverage":{
                "status":"observed","exhaustive":false,"admissible_instances":"1",
                "initialized_instances":"1","responses":[
                    {"no_trigger":"0","immediate":"0","pending":"1","pending_seeds":"1"}
                ]
            }
        }),
    );
    assert!(read(&report).is_ok());
    report["probes"][0]["evidence"]["result"]["has_witness"] = json!(false);
    assert!(read(&report).is_err(), "violation lacked a witness");
    report["probes"][0]["evidence"]["result"]["has_witness"] = json!(true);
    report["status"] = json!("cutoff");
    report["probes"][0]["status"] = json!("cutoff");
    report["probes"][0]["diagnostic"] =
        json!({"kind":"cutoff","message":"Work limit reached","span":null});
    assert!(
        read(&report).is_err(),
        "a cutoff claimed a definitive verdict"
    );
    report["probes"][0]["evidence"]["result"]["verdict"] = json!("cutoff");
    assert!(read(&report).is_err(), "a cutoff claimed a witness");
    report["probes"][0]["evidence"]["result"]["has_witness"] = json!(false);
    assert!(
        read(&report).is_ok(),
        "a cutoff can still observe a trigger"
    );
    report["probes"][0]["evidence"]["trigger_coverage"]["exhaustive"] = json!(true);
    assert!(read(&report).is_err(), "a cutoff cannot exhaust coverage");
    let coverage = &mut report["probes"][0]["evidence"]["trigger_coverage"];
    coverage["exhaustive"] = json!(false);
    coverage["initialized_instances"] = json!("0");
    assert!(
        read(&report).is_err(),
        "a response scan requires initialization"
    );
    let evidence = &mut report["probes"][0]["evidence"];
    evidence["finding"] = json!("unknown");
    evidence["trigger_coverage"]["responses"][0] =
        json!({"no_trigger":"0","immediate":"0","pending":"0","pending_seeds":"0"});
    assert!(
        read(&report).is_ok(),
        "the cutoff can precede initialization"
    );
}

#[test]
fn a_complete_fault_probe_requires_the_corresponding_finding() {
    let mut data = complete_standard_report(
        "fault",
        json!({
            "finding":"fault_reachable",
            "result":{"verdict":"found","states":"2","named_edges":"1","has_witness":true}
        }),
    );
    assert!(read(&data).is_ok());
    data["probes"][0]["evidence"]["finding"] = json!("unknown");
    assert!(read(&data).is_err());
    data["probes"][0]["evidence"]["result"]["verdict"] = json!("cutoff");
    assert!(read(&data).is_err());
}

#[test]
fn definitive_fault_and_witness_findings_require_complete_probes() {
    for (kind, evidence) in [
        (
            "fault",
            json!({
                "finding":"fault_reachable",
                "result":{"verdict":"found","states":"1","named_edges":"0","has_witness":true}
            }),
        ),
        (
            "fault",
            json!({
                "finding":"fault_unreachable",
                "result":{"verdict":"unreachable","states":"1","named_edges":"0","has_witness":false}
            }),
        ),
        (
            "witness",
            json!({
                "finding":"witness_requirements_met",
                "verified_witness":{
                    "trace_sha256":"b".repeat(64),"instance":{"scope":{},"bindings":[]},
                    "calls":1,"complete":true,
                    "events":[{"required":{"name":"deliver","arguments":[]},"first_call":1}]
                }
            }),
        ),
        (
            "witness",
            json!({
                "finding":"witness_events_missing",
                "verified_witness":{
                    "trace_sha256":"b".repeat(64),"instance":{"scope":{},"bindings":[]},
                    "calls":1,"complete":true,
                    "events":[{"required":{"name":"deliver","arguments":[]},"first_call":null}]
                }
            }),
        ),
    ] {
        let mut report = complete_standard_report(kind, evidence);
        assert!(read(&report).is_ok());
        let finding = report["probes"][0]["evidence"]["finding"].clone();
        let probe_evidence = &report["probes"][0]["evidence"];
        let mut impossible = report.clone();
        if kind == "fault" {
            impossible["probes"][0]["evidence"]["result"]["has_witness"] =
                json!(!probe_evidence["result"]["has_witness"].as_bool().unwrap());
            assert!(read(&impossible).is_err());
        } else {
            let first = probe_evidence["verified_witness"]["events"][0].clone();
            for length in [0, 1, 64, 65] {
                impossible["probes"][0]["evidence"]["verified_witness"]["events"] =
                    json!(vec![first.clone(); length]);
                assert_eq!(read(&impossible).is_ok(), matches!(length, 1 | 64));
            }
        }
        for (status, diagnostic) in [("cutoff", "cutoff"), ("error", "input")] {
            report["probes"][0]["evidence"]["finding"] = finding.clone();
            report["status"] = json!(status);
            report["probes"][0]["status"] = json!(status);
            report["probes"][0]["diagnostic"] =
                json!({"kind":diagnostic,"message":"Probe did not finish","span":null});
            assert!(
                read(&report).is_err(),
                "{} finding survived a {status}",
                finding
            );
            report["probes"][0]["evidence"]["finding"] = json!("unknown");
            assert!(
                read(&report).is_err(),
                "unknown hid unfinished {kind} evidence"
            );
        }
    }
}

#[test]
fn incomplete_witness_probe_keeps_events_observed_before_the_limit() {
    let mut report = complete_standard_report(
        "witness",
        json!({
            "verified_witness":{
                "trace_sha256":"b".repeat(64),
                "instance":{"scope":{},"bindings":[]},
                "calls":2,"complete":false,
                "events":[
                    {"required":{"name":"deliver","arguments":[]},"first_call":1},
                    {"required":{"name":"acknowledge","arguments":[]},"first_call":null}
                ]
            }
        }),
    );
    report["status"] = json!("cutoff");
    report["probes"][0]["status"] = json!("cutoff");
    report["probes"][0]["diagnostic"] =
        json!({"kind":"cutoff","message":"Work limit reached","span":null});
    assert!(read(&report).is_ok());
    report["probes"][0]["evidence"]["result"] =
        json!({"verdict":"found","states":"1","named_edges":"0","has_witness":true});
    assert!(
        read(&report).is_err(),
        "witness probe carried a reachability result"
    );
}

#[test]
fn a_fault_cutoff_carries_only_incomplete_reachability_evidence() {
    let mut report = complete_standard_report(
        "fault",
        json!({"result":{"verdict":"cutoff","states":"1","named_edges":"0","has_witness":false}}),
    );
    report["status"] = json!("cutoff");
    report["probes"][0]["status"] = json!("cutoff");
    report["probes"][0]["diagnostic"] =
        json!({"kind":"cutoff","message":"Work limit reached","span":null});
    assert!(read(&report).is_ok());
    report["probes"][0]["evidence"]["result"]["has_witness"] = json!(true);
    assert!(read(&report).is_err(), "cutoff claimed a fault witness");
    report["probes"][0]["evidence"]["result"]["has_witness"] = json!(false);
    report["probes"][0]["evidence"]["result"]["verdict"] = json!("holds");
    assert!(
        read(&report).is_err(),
        "fault probe carried an invariant result"
    );
}

#[test]
fn a_complete_witness_probe_requires_a_finding_and_exact_work() {
    let mut data = complete_standard_report(
        "witness",
        json!({
            "finding":"witness_requirements_met",
            "verified_witness":{
                "trace_sha256":"b".repeat(64),
                "instance":{"scope":{},"bindings":[]},
                "calls":1,"complete":true,
                "events":[{"required":{"name":"deliver","arguments":[]},"first_call":1}]
            }
        }),
    );
    assert!(read(&data).is_ok());
    data["probes"][0]["evidence"]["finding"] = json!("unknown");
    assert!(read(&data).is_err());
    data["probes"][0]["evidence"]["finding"] = json!("witness_requirements_met");
    data["probes"][0]["evidence"]["work_is_lower_bound"] = json!(true);
    data["work_is_lower_bound"] = json!(true);
    assert!(read(&data).is_err());
}

fn streamed(report: &QualityReport) -> Vec<u8> {
    let mut writer = QualityWriter::begin(
        Vec::new(),
        report.schema,
        &report.engine,
        &report.source_sha256,
    )
    .unwrap();
    for row in &report.probes {
        writer.write_probe(row).unwrap();
    }
    writer.finish(&report.completion).unwrap()
}

proptest! {
    #[test]
    fn streaming_preserves_the_versioned_envelope(
        version in 1u8..=3,
        errors in prop::collection::vec(any::<bool>(), 1..=8),
        limit in prop_oneof![Just(0), Just(u64::MAX), any::<u64>()],
    ) {
        let mut original = report();
        original["schema"] = json!(format!("model-workbench/quality/v{version}"));
        let budget_empty = limit == 0;
        original["status"] = if !budget_empty && errors.contains(&true) {
            json!("error")
        } else {
            json!("cutoff")
        };
        original["work"] = json!("0");
        original["work_limit"] = json!(limit.to_string());
        original["probes"] = json!(errors.iter().enumerate().map(|(index, error)| {
            let mut probe = json!({
                "id":format!("probe \"{index}\" 🪴"),
                "scenario":"S", "property":"Progress", "kind":"trigger",
                "evidence":null, "diagnostic":null, "status":"unstarted"
            });
            if !budget_empty {
                let kind = if *error { "evaluation" } else { "cutoff" };
                probe["diagnostic"] = json!({"kind":kind,"message":"Line 1\nLine 2","span":null});
                probe["status"] = json!(if *error { "error" } else { "cutoff" });
            }
            if version >= 2 {
                probe["expect"] = Value::Null;
                probe["judgement"] = Value::Null;
                probe["reason"] = Value::Null;
                if index == 0 {
                    probe["expect"] = json!({"kind":"holds_with_all_pending","bindings":"1"});
                    probe["judgement"] = json!("unresolved");
                    probe["reason"] = probe["status"].clone();
                }
            }
            probe
        }).collect::<Vec<_>>());
        let decoded = read(&original).unwrap();
        let bytes = streamed(&decoded);
        prop_assert_eq!(&bytes, &serde_json::to_vec(&decoded).unwrap());
        prop_assert_eq!(serde_json::to_value(QualityReport::decode(&bytes).unwrap()).unwrap(), original);
    }
}

#[test]
fn historic_cutoff_and_unstarted_rows_round_trip_without_losing_their_scope() {
    let original = report();
    let decoded = read(&original).unwrap();
    assert_eq!(decoded.schema, ReportSchema::V3);
    assert_eq!(decoded.probes[0].status, ProbeStatus::Cutoff);
    assert_eq!(decoded.probes[1].status, ProbeStatus::Unstarted);
    assert_eq!(streamed(&decoded), serde_json::to_vec(&decoded).unwrap());
    assert_eq!(serde_json::to_value(decoded).unwrap(), original);

    let mut legacy = report();
    legacy["schema"] = json!("model-workbench/quality/v1");
    legacy["probes"].as_array_mut().unwrap().remove(0);
    legacy["work"] = json!("0");
    let second = legacy["probes"][0].as_object_mut().unwrap();
    for key in ["expect", "judgement", "reason"] {
        second.remove(key);
    }
    assert_eq!(
        serde_json::to_value(read(&legacy).unwrap()).unwrap(),
        legacy
    );
}

#[test]
fn rejects_invented_work_scope_assertions_and_absence() {
    let mut different_scope = report();
    different_scope["probes"][0]["evidence"]["selection"]["scenario"] = json!("Other");
    assert!(read(&different_scope).is_err());
    let mut wrong_work = report();
    wrong_work["work"] = json!("10");
    assert!(read(&wrong_work).is_err());
    let mut wrong_status = report();
    wrong_status["status"] = json!("complete");
    assert!(read(&wrong_status).is_err());
    let mut absent_proof = report();
    absent_proof["probes"][0]["evidence"]["branches"]["exhaustive"] = json!(true);
    assert!(read(&absent_proof).is_err());
    let mut missing_expectation = report();
    missing_expectation["probes"][0]["expect"] = Value::Null;
    assert!(read(&missing_expectation).is_err());
    let mut unknown_judgement = report();
    unknown_judgement["probes"][0]["judgement"] = json!("unknown");
    assert!(read(&unknown_judgement).is_err());
}

#[test]
fn rejects_incomplete_judgements_lower_bounds_and_positional_branches() {
    let mut claimed = report();
    claimed["probes"][0]["judgement"] = json!("met");
    assert!(read(&claimed).is_err());

    let mut claimed = report();
    claimed["work_is_lower_bound"] = json!(true);
    assert!(read(&claimed).is_err());

    let mut claimed = report();
    claimed["probes"][0]["evidence"]["branches"] = json!([1, 5, 2, [0], false]);
    assert!(read(&claimed).is_err());

    let mut claimed = report();
    claimed["probes"][1]["expect"] = json!({"kind":"holds_with_visited_arms","arms":[0]});
    claimed["probes"][1]["judgement"] = json!("unresolved");
    assert!(read(&claimed).is_err());

    let mut claimed = report();
    claimed["probes"][0]["expect"] = Value::Null;
    claimed["probes"][0]["judgement"] = Value::Null;
    claimed["probes"][0]["reason"] = Value::Null;
    assert!(read(&claimed).is_err());
}

#[test]
fn a_complete_action_probe_requires_action_activity_evidence() {
    let mut original = report();
    original["work_limit"] = json!("20");
    original["probes"][1] = json!({
        "id":"actions","kind":"actions","scenario":"S","property":"Safe","status":"complete",
        "diagnostic":null,"expect":null,"judgement":null,"reason":null,
        "evidence":{
            "finding":"unknown","work":"1","work_is_lower_bound":false,
            "selection":{"model":"M","scenario":"S","property":"Safe","scope":{},"bindings":[]},
            "action_activity":{
                "exhaustive":true,"initialized_instances":"1",
                "rows":[{"action":"deliver","named":"0","changing":"0","finding":"disabled"}]
            },
        }
    });
    original["work"] = json!("13");
    assert!(read(&original).is_ok());
    let mut wrong = original.clone();
    wrong["probes"][1]["kind"] = json!("fault");
    assert!(read(&wrong).is_err());
    let mut wrong = original;
    wrong["probes"][1]["evidence"]
        .as_object_mut()
        .unwrap()
        .remove("action_activity");
    assert!(read(&wrong).is_err());
}

#[test]
fn completed_branch_expectations_cannot_claim_unentered_arms() {
    let mut result = report();
    result["probes"].as_array_mut().unwrap().pop();
    result["status"] = json!("complete");
    result["probes"][0]["status"] = json!("complete");
    result["probes"][0]["diagnostic"] = Value::Null;
    result["probes"][0]["evidence"]["result"]["verdict"] = json!("holds");
    result["probes"][0]["evidence"]["branches"]["exhaustive"] = json!(true);
    result["probes"][0]["judgement"] = json!("unmet");
    result["probes"][0]["reason"] = json!("branch_missing");
    let decoded = read(&result).unwrap();
    assert_eq!(streamed(&decoded), serde_json::to_vec(&decoded).unwrap());
    let mut unresolved = result.clone();
    unresolved["probes"][0]["judgement"] = json!("unresolved");
    unresolved["probes"][0]["reason"] = json!("cutoff");
    assert!(read(&unresolved).is_err());
    result["probes"][0]["judgement"] = json!("met");
    result["probes"][0]["reason"] = Value::Null;
    assert!(read(&result).is_err());
}

#[test]
fn an_unreachable_fault_finding_requires_an_unreachable_result() {
    let mut result = report();
    result["work_limit"] = json!("20");
    result["work"] = json!("13");
    result["probes"][1] = json!({
        "id":"fault","kind":"fault","scenario":"S","property":"Bad","status":"complete",
        "diagnostic":null,"expect":null,"judgement":null,"reason":null,
        "evidence":{
            "finding":"fault_unreachable","work":"1","work_is_lower_bound":false,
            "selection":{"model":"M","scenario":"S","property":"Bad","scope":{},"bindings":[]},
            "result":{"verdict":"unreachable","states":"1","named_edges":"0","has_witness":false}
        }
    });
    assert!(read(&result).is_ok());
    result["probes"][1]["evidence"]["result"]["verdict"] = json!("found");
    assert!(read(&result).is_err());
}

#[test]
fn retains_a_completed_trigger_scan_when_the_expectation_cannot_be_judged() {
    let mut data = report();
    data["status"] = json!("error");
    data["work"] = json!("2");
    data["probes"] = json!([{
        "id":"trigger","kind":"trigger","scenario":"S","property":"Progress","status":"error",
        "diagnostic":{"kind":"input","message":"Expected one response","span":null},
        "expect":{"kind":"holds_with_all_pending","bindings":"1"},
        "judgement":"unresolved","reason":"error",
        "evidence":{
            "finding":"trigger_absent","work":"2","work_is_lower_bound":false,
            "selection":{"model":"M","scenario":"S","property":"Progress","scope":{},"bindings":[]},
            "result":{"verdict":"holds","states":"1","named_edges":"0","has_witness":false},
            "trigger_coverage":{
                "status":"observed","exhaustive":true,"admissible_instances":"1","initialized_instances":"1",
                "responses":[
                    {"no_trigger":"1","immediate":"0","pending":"0","pending_seeds":"0"},
                    {"no_trigger":"1","immediate":"0","pending":"0","pending_seeds":"0"}
                ]
            }
        }
    }]);
    assert!(read(&data).is_ok());
    data["probes"][0]["evidence"]["trigger_coverage"]["admissible_instances"] = json!("2");
    assert!(
        read(&data).is_err(),
        "exhaustive coverage requires every admissible instance"
    );
    data["probes"][0]["evidence"]["trigger_coverage"]["exhaustive"] = json!(false);
    assert!(read(&data).is_err());

    let evidence = &mut data["probes"][0]["evidence"];
    evidence["finding"] = json!("trigger_present");
    evidence["trigger_coverage"]["responses"][0] =
        json!({"no_trigger":"0","immediate":"0","pending":"1","pending_seeds":"1"});
    evidence["result"]["verdict"] = json!("violation");
    evidence["result"]["has_witness"] = json!(true);
    assert!(
        read(&data).is_ok(),
        "an invalid expectation preserves a completed violation"
    );
    data["probes"][0]["evidence"]["trigger_coverage"]["exhaustive"] = json!(true);
    assert!(read(&data).is_err(), "a violation cannot exhaust coverage");
    data["probes"][0]["evidence"]["trigger_coverage"]["exhaustive"] = json!(false);
    data["probes"][0]["evidence"]["trigger_coverage"]["initialized_instances"] = json!("0");
    assert!(
        read(&data).is_err(),
        "a completed result requires observed coverage"
    );
}

#[test]
fn a_met_pending_expectation_requires_the_declared_pending_count() {
    let mut data = report();
    data["status"] = json!("complete");
    data["work"] = json!("2");
    data["probes"] = json!([{
        "id":"trigger","kind":"trigger","scenario":"S","property":"Progress","status":"complete",
        "diagnostic":null,
        "expect":{"kind":"holds_with_all_pending","bindings":"1"},
        "judgement":"met","reason":null,
        "evidence":{
            "finding":"trigger_present","work":"2","work_is_lower_bound":false,
            "selection":{"model":"M","scenario":"S","property":"Progress","scope":{},"bindings":[]},
            "result":{"verdict":"holds","states":"1","named_edges":"0","has_witness":false},
            "trigger_coverage":{
                "status":"observed","exhaustive":true,"admissible_instances":"1","initialized_instances":"1",
                "responses":[{"no_trigger":"0","immediate":"0","pending":"1","pending_seeds":"1"}]
            }
        }
    }]);
    assert!(read(&data).is_ok());
    data["probes"][0]["expect"]["bindings"] = json!("2");
    assert!(read(&data).is_err());
}
