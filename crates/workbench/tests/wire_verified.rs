use model_workbench::wire::execute_json;
use model_workbench_protocol::check::v2::{CheckResultV2, Verdict};
use serde_json::{Value, json};

const PUBLISHING: &str = include_str!("../../../examples/structural-proof/publishing.model");
const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

fn call(value: Value) -> Value {
    serde_json::from_str(&execute_json(&value.to_string())).unwrap()
}

fn request(source: &str, scenario: &str, property: &str, solver: &str) -> Value {
    json!({
        "operation": "check_verified",
        "source": source,
        "scenario": scenario,
        "property": property,
        "solver": solver,
    })
}

fn result(response: &Value) -> CheckResultV2<'static> {
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["report"]["kind"], "verified_check");
    CheckResultV2::decode(&serde_json::to_vec(&response["report"]["result"]).unwrap()).unwrap()
}

#[test]
fn verified_temporal_reports_keep_replay_and_pinned_checks() {
    let request = request(FAIR_LOCK, "Weak", "NoStarvation", "auto");
    let report = call(request.clone());
    assert_eq!(result(&report).verdict, Verdict::Violation);
    let replay = call(json!({
        "operation": "replay",
        "source": FAIR_LOCK,
        "trace": report["report"]["trace"],
    }));
    assert_eq!(replay["ok"], true, "{replay}");

    let mut pinned = request;
    pinned["instance"] = report["report"]["instance_artifact"].clone();
    let outcome = call(pinned.clone());
    assert_eq!(result(&outcome).verdict, Verdict::Violation);
    assert_eq!(
        outcome["report"]["result"]["solver"]["reason"],
        "pinned_configuration"
    );
    assert!(outcome["report"]["result"]["judgement"].is_null());

    pinned["solver"] = json!("owned");
    assert_eq!(call(pinned)["error"]["kind"], "unsupported");
}

#[test]
fn explicit_mode_is_required_and_exact_work_budgets_are_preserved() {
    let mut query = request(FAIR_LOCK, "Weak", "NoStarvation", "auto");
    query["options"] = json!({"work_limit": "0"});
    let report = call(query.clone());
    assert_eq!(result(&report).verdict, Verdict::Cutoff);
    assert_eq!(report["report"]["result"]["work_limit"], "0");

    let mut missing_artifact = query.clone();
    missing_artifact["instance"] = Value::Null;
    assert_eq!(call(missing_artifact)["error"]["kind"], "input");

    query.as_object_mut().unwrap().remove("solver");
    assert_eq!(call(query)["ok"], false);
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn structural_negatives_are_checked_before_a_portable_holds() {
    let mut query = request(PUBLISHING, "S", "Valid", "auto");
    let report = call(query.clone());
    assert_eq!(result(&report).verdict, Verdict::Holds);
    assert_eq!(report["report"]["result"]["solver"]["selected"], "owned");
    assert_eq!(
        report["report"]["result"]["evidence"]["basis"],
        json!({"kind": "checked_contradiction", "phase": "target"})
    );
    assert!(report["report"]["instance_artifact"].is_string());
    assert!(report["report"]["trace"].is_null());

    let impossible = PUBLISHING.replace("scenario S", "fact Impossible = false\n  scenario S");
    let empty = call(request(&impossible, "S", "Valid", "auto"));
    assert_eq!(result(&empty).verdict, Verdict::NoAdmissibleConfiguration);
    assert_eq!(
        empty["report"]["result"]["evidence"]["basis"],
        json!({"kind": "checked_contradiction", "phase": "facts"})
    );
    assert!(empty["report"]["instance_artifact"].is_null());

    query["options"] = json!({"work_limit": "0"});
    let report = call(query);
    assert_eq!(result(&report).verdict, Verdict::Cutoff);
    assert_eq!(
        report["report"]["result"]["evidence"]["basis"]["kind"],
        "incomplete"
    );
}

#[cfg(not(feature = "owned-structural-solver"))]
#[test]
fn portable_build_without_owned_support_reports_fallback_and_rejects_explicit_owned() {
    let mut query = request(PUBLISHING, "S", "Valid", "auto");
    query["options"] = json!({"work_limit": "0"});
    let report = call(query.clone());
    assert_eq!(result(&report).verdict, Verdict::Cutoff);
    assert_eq!(
        report["report"]["result"]["solver"]["reason"],
        "solver_unavailable"
    );
    query["solver"] = json!("owned");
    assert_eq!(call(query)["error"]["kind"], "unsupported");
}

#[test]
fn same_query_reports_cannot_be_swapped_between_opposite_pins() {
    let source = "model Dual { const x: Bool predicate Yes = x predicate No = not x
        invariant Safe = x scenario S {} find instance Yes in S find instance No in S check Safe in S }";
    let pin = |name| {
        call(request(source, "S", name, "auto"))["report"]["instance_artifact"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (yes, no) = (pin("Yes"), pin("No"));
    let mut session = model_workbench::wire::Session::default();
    for (supplied, other, expected) in
        [(&yes, &no, Verdict::Holds), (&no, &yes, Verdict::Violation)]
    {
        let mut query = request(source, "S", "Safe", "auto");
        query["instance"] = json!(supplied);
        let answer = call(query.clone());
        assert_eq!(result(&answer).verdict, expected);
        let report = &answer["report"];
        let text = report.to_string();
        assert!(session.matches_verified_evidence(source, &text, Some(supplied)));
        assert!(!session.matches_verified_evidence(source, &text, Some(other)));
        let mut swapped = report.clone();
        swapped["instance_artifact"] = json!(other);
        assert!(!session.matches_verified_evidence(source, &swapped.to_string(), Some(supplied)));
        query["options"] = json!({"work_limit":"0"});
        let cutoff = call(query);
        assert_eq!(result(&cutoff).verdict, Verdict::Cutoff);
        let text = cutoff["report"].to_string();
        assert!(session.matches_verified_evidence(source, &text, Some(supplied)));
        assert!(!session.matches_verified_evidence(source, &text, Some(other)));
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn agent_rejects_unchecked_absence_and_inflated_work() {
    let mut query = request(PUBLISHING, "S", "Valid", "auto");
    query["options"] = json!({"work_limit":"5000000"});
    let answer = call(query);
    let report = &answer["report"];
    let mut session = model_workbench::wire::Session::default();
    let mut valid = |value: &Value| {
        let mut reply = report.clone();
        reply["result"] = value.clone();
        session.matches_verified_evidence(PUBLISHING, &reply.to_string(), None)
    };
    let original = &report["result"];
    assert!(valid(original));
    let mut edited = original.clone();
    edited["evidence"]["basis"]["kind"] = json!("reported_contradiction");
    assert!(!valid(&edited));
    edited = original.clone();
    edited["evidence"]["work"]["budget"]["used"] = json!("5000001");
    assert!(!valid(&edited));
}

#[test]
fn only_the_trace_for_this_question_and_witness_can_accompany_a_check() {
    let rollback = include_str!("../../../examples/rollback/rollback.model");
    let mut session = model_workbench::wire::Session::default();
    let query =
        |property| call(request(rollback, "reorderable", property, "auto"))["report"].clone();
    let mut report = query("ConvergedWhenQuiescent");
    let other = query("Quiescent");
    assert!(session.matches_verified_evidence(rollback, &report.to_string(), None));
    assert!(session.matches_verified_evidence(rollback, &other.to_string(), None));
    assert_ne!(report["trace"], other["trace"]);
    report["trace"] = other["trace"].clone();
    assert!(!session.matches_verified_evidence(rollback, &report.to_string(), None));
    let mut temporal = call(request(FAIR_LOCK, "Weak", "NoStarvation", "auto"))["report"].clone();
    assert!(session.matches_verified_evidence(FAIR_LOCK, &temporal.to_string(), None));
    temporal["trace"] = Value::Null;
    assert!(!session.matches_verified_evidence(FAIR_LOCK, &temporal.to_string(), None));
}

#[test]
fn canonical_requests_keep_ordered_keys_even_before_search_starts() {
    let source = include_str!("../../../examples/pip/packages.model");
    for operation in ["check", "check_verified"] {
        let mut query = json!({"operation":operation,"source":source,"scenario":"inferred","property":"VersionClash"});
        if operation == "check_verified" {
            query["solver"] = json!("auto");
        }
        let plain = call(query.clone());
        assert_eq!(plain["ok"], true);
        assert!(plain["report"].get("canonical_keys").is_none());
        for keys in [json!(["version", "name"]), json!(["name", "version"])] {
            for limit in ["0", "5000000"] {
                query["options"] = json!({"work_limit":limit,"symmetry":{"keys":keys}});
                let reply = call(query.clone());
                assert_eq!(reply["ok"], true, "{reply}");
                assert_eq!(reply["report"]["canonical_keys"], keys);
            }
        }
    }
}

#[test]
fn replay_evidence_keeps_exact_steps_bindings_and_loop_across_encodings() {
    let mut session = model_workbench::wire::Session::default();
    for (source, scenario, property) in [
        (
            include_str!("../../../examples/rollback/rollback.model"),
            "reorderable",
            "ConvergedWhenQuiescent",
        ),
        (FAIR_LOCK, "Weak", "NoStarvation"),
        (
            include_str!("../../../examples/pip/packages.model"),
            "inferred",
            "InstalledDependencies",
        ),
    ] {
        let check = call(request(source, scenario, property, "auto"));
        let original = check["report"]["trace"].as_str().unwrap();
        let mut traces = vec![original.to_owned(), format!(" {original}\n")];
        if scenario == "reorderable" {
            let envelope: Value = serde_json::from_str(original).unwrap();
            let p = &envelope["payload"];
            let w = &p["witness"];
            let steps: Vec<_> = w["steps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| json!([s["action"], s["arguments"], s["destination"]]))
                .collect();
            traces.push(
                json!([
                    envelope["version"],
                    envelope["sha256"],
                    [
                        p["source_sha256"],
                        p["model"],
                        p["scenario"],
                        p["property"],
                        p["bindings"],
                        [w["initial"], steps]
                    ]
                ])
                .to_string(),
            );
        }
        for trace in traces {
            let replay = call(json!({"operation":"replay","source":source,"trace":trace}));
            let report = &replay["report"];
            assert!(
                session.matches_replay_evidence(source, &trace, &report.to_string()),
                "{replay}"
            );
            let mut rejects = |altered: Value| {
                assert!(!session.matches_replay_evidence(source, &trace, &altered.to_string()))
            };
            let mut altered = report.clone();
            altered["selection"]
                .as_object_mut()
                .unwrap()
                .remove("bindings");
            rejects(altered);
            let mut altered = report.clone();
            altered["selection"]["scope"] = json!({"Unknown":["Injected"]});
            altered["instance"]["scope"] = altered["selection"]["scope"].clone();
            rejects(altered);
            if scenario == "inferred" {
                let mut altered = report.clone();
                assert_ne!(
                    altered["selection"]["bindings"],
                    altered["instance"]["bindings"]
                );
                altered["selection"]["bindings"] = altered["instance"]["bindings"].clone();
                rejects(altered);
            }
            for field in ["trace_sha256", "instance", "witness", "lasso"] {
                let mut altered = report.clone();
                altered.as_object_mut().unwrap().remove(field);
                rejects(altered);
            }
            for index in 0..report["witness"]["steps"].as_array().unwrap().len() {
                for field in ["action", "arguments", "destination"] {
                    let mut altered = report.clone();
                    altered["witness"]["steps"][index][field] = Value::Null;
                    rejects(altered);
                }
            }
            let mut altered = report.clone();
            altered["witness"]["steps"].as_array_mut().unwrap().pop();
            rejects(altered);
            let mut altered = report.clone();
            altered["instance"]["bindings"] = json!([false]);
            rejects(altered);
            if !report["lasso"].is_null() {
                let mut altered = report.clone();
                altered["lasso"]["trigger"] = json!(999);
                rejects(altered);
                let mut altered = report.clone();
                altered["lasso"]["loop_start"] = json!(999);
                rejects(altered);
            }
        }
    }
}

#[test]
fn replay_explains_weak_fairness_without_changing_the_budget_or_witness() {
    use model_workbench_protocol::replay_fairness::Explanation;
    for (source, scenario, property) in [
        (FAIR_LOCK, "Weak", "NoStarvation"),
        (FAIR_LOCK, "Weak", "BothWaiting"),
    ] {
        let checked = call(request(source, scenario, property, "auto"));
        let mut input =
            json!({"operation":"replay","source":source,"trace":checked["report"]["trace"]});
        let plain = call(input.clone());
        assert_eq!(plain["ok"], true, "{plain}");
        let work = plain["report"]["work"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        input["work_limit"] = json!(work.to_string());
        input["explain_fairness"] = json!(true);
        let mut session = model_workbench::wire::Session::default();
        let mut detailed: Value =
            serde_json::from_str(&session.execute_json(&input.to_string())).unwrap();
        let trace = input["trace"].as_str().unwrap();
        assert!(session.matches_replay_evidence(source, trace, &detailed["report"].to_string()));
        assert_eq!(detailed["ok"], true, "{detailed}");
        if property == "NoStarvation" {
            let Explanation::Loop {
                rules,
                grounded_rules,
                ..
            } = Explanation::from_report(&detailed["report"]).unwrap();
            assert_eq!(grounded_rules, 4);
            let edges = &detailed["report"]["disabling_edges"];
            assert_eq!(edges["kind"], "replay_disabling_v1");
            let index = rules
                .iter()
                .position(|r| r.action == "acquire" && r.satisfied_count == 0)
                .unwrap();
            assert_eq!(edges["rules"][index], json!({"count":2,"sources":[2,5]}));
            for replacement in [None, Some(json!([])), Some(json!([1]))] {
                let mut changed = detailed["report"].clone();
                if let Some(value) = replacement {
                    changed["disabling_edges"]["rules"][index]["sources"] = value;
                } else {
                    changed.as_object_mut().unwrap().remove("disabling_edges");
                }
                assert!(!session.matches_replay_evidence(source, trace, &changed.to_string()));
            }
            let mut forged = detailed["report"].clone();
            forged["fairness"]["grounded_rules"] = json!(0);
            forged["fairness"]["rules"] = json!([]);
            forged["disabling_edges"]["rules"] = json!([]);
            assert!(Explanation::from_report(&forged).is_some());
            assert!(!session.matches_replay_evidence(source, trace, &forged.to_string()));
            let waiting = rules
                .iter()
                .find(|r| r.action == "acquire" && r.satisfied_count == 0)
                .unwrap();
            assert!(waiting.enabled_count > 0 && waiting.enabled_count < waiting.positions.len());
        }
        session.execute_json("{}");
        assert!(!session.matches_replay_evidence(source, trace, &detailed["report"].to_string()));
        if property == "NoStarvation" {
            detailed["report"]
                .as_object_mut()
                .unwrap()
                .remove("disabling_edges");
        }
        let evidence = detailed["report"]
            .as_object_mut()
            .unwrap()
            .remove("fairness")
            .unwrap();
        assert_eq!(evidence.is_null(), property == "BothWaiting");
        assert_eq!(plain, detailed);
        input["work_limit"] = json!((work - 1).to_string());
        let stopped = call(input.clone());
        input["explain_fairness"] = json!(false);
        assert_eq!(stopped, call(input));
        assert_eq!(stopped["ok"], false);
    }
}

#[test]
fn diagnostic_cutoffs_do_not_change_strict_replay() {
    use model_workbench_protocol::{
        replay_fairness::{Disabling, Explanation},
        replay_guards::Guards,
    };
    let checked = call(request(FAIR_LOCK, "Weak", "NoStarvation", "auto"));
    let trace = checked["report"]["trace"].as_str().unwrap();
    let mut input =
        json!({"operation":"replay","source":FAIR_LOCK,"trace":trace,"explain_fairness":true});
    let original = call(input.clone());
    let report = &original["report"];
    let disabling =
        Disabling::from_report(report, &Explanation::from_report(report).unwrap()).unwrap();
    let mut session = model_workbench::wire::Session::default();
    input["guard_work_limit"] = json!("1000000");
    let complete = call(input.clone());
    let needed = complete["report"]["guards"]["work"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!(needed > 1);
    for limit in [0, 1, needed - 1, needed, needed + 1] {
        input["guard_work_limit"] = json!(limit.to_string());
        let mut response: Value =
            serde_json::from_str(&session.execute_json(&input.to_string())).unwrap();
        assert!(session.matches_replay_evidence(FAIR_LOCK, trace, &response["report"].to_string()));
        let mut forged = response["report"].clone();
        forged["guards"]["work_limit"] = json!((limit + 1).to_string());
        assert!(!session.matches_replay_evidence(FAIR_LOCK, trace, &forged.to_string()));
        let raw = response["report"]
            .as_object_mut()
            .unwrap()
            .remove("guards")
            .unwrap();
        assert_eq!(response, original);
        let parsed = Guards::read(&raw, &disabling, FAIR_LOCK, limit).unwrap();
        if !parsed.exhausted {
            let mut underpaid = raw.clone();
            underpaid["work"] = json!(parsed.edges.len().to_string());
            assert!(Guards::read(&underpaid, &disabling, FAIR_LOCK, limit).is_none());
        }
        assert_eq!(parsed.exhausted, limit < needed);
        assert_eq!(parsed.work.0, needed.min(limit));
        assert!(Guards::read(&raw, &disabling, FAIR_LOCK, limit + 1).is_none());
        for (field, value) in [
            ("rule", json!(99)),
            ("source", json!(99)),
            (
                "evidence",
                json!({"status":"false_guard","span":{"start":1,"end":0}}),
            ),
        ] {
            let mut bad = raw.clone();
            bad["edges"][0][field] = value;
            assert!(Guards::read(&bad, &disabling, FAIR_LOCK, limit).is_none());
        }
    }
    input["explain_fairness"] = json!(false);
    assert_eq!(call(input)["ok"], false);
}

#[test]
fn verified_presentations_bind_even_witnessless_selections_and_reset_on_error() {
    use sha2::{Digest, Sha256};
    let source = include_str!("../../../examples/rollback/rollback.model");
    let mut session = model_workbench::wire::Session::default();
    for (scenario, limit, expected) in [
        ("fifo", "5000000", Verdict::Holds),
        ("reorderable", "5000000", Verdict::Violation),
        ("fifo", "0", Verdict::Cutoff),
    ] {
        let mut query = request(source, scenario, "ConvergedWhenQuiescent", "auto");
        query["options"] = json!({"work_limit":limit});
        let raw = session.execute_json(&query.to_string());
        let reply: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(raw, reply.to_string());
        assert_eq!(result(&reply).verdict, expected);
        use std::fmt::Write;
        let mut hash = String::new();
        for byte in Sha256::digest(raw) {
            write!(hash, "{byte:02x}").unwrap();
        }
        assert_eq!(session.presentation_sha256(), Some(hash));
    }
    session.execute_json("{}");
    assert_eq!(session.presentation_sha256(), None);
}
