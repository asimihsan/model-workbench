use model_workbench::wire::Session;
use serde_json::{Value, json};

const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
const PREFIX: &str = include_str!("fixtures/behavior-contrast-prefix.model");

fn request(session: &mut Session, request: &Value) -> Value {
    serde_json::from_str(&session.execute_json(&request.to_string())).unwrap()
}

fn checked_contrast(session: &mut Session, input: &Value) -> Value {
    use sha2::{Digest, Sha256};
    let bytes = session.execute_json(&input.to_string());
    use std::fmt::Write as _;
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(bytes.as_bytes()) {
        write!(digest, "{byte:02x}").unwrap();
    }
    assert_eq!(session.presentation_sha256(), Some(digest));
    let response: Value = serde_json::from_str(&bytes).unwrap();
    response
}

#[test]
fn fairness_contrast_retains_both_verdicts_and_rejects_stale_trace() {
    let mut session = Session::default();
    let mut input = json!({
        "operation": "contrast", "mode": "fairness", "source": FAIR_LOCK,
        "baseline": "Weak", "alternative": "Strong", "property": "NoStarvation",
    });
    let response = checked_contrast(&mut session, &input);
    assert_eq!(response["ok"], true, "{response}");
    let report = &response["report"];
    assert_eq!(report["status"], "complete");
    assert_eq!(report["baseline"]["result"]["outcome"], "violation");
    assert_eq!(report["alternative"]["result"]["outcome"], "holds");
    assert_eq!(report["assessment"]["disposition"], "excluded_by_fairness");
    assert_eq!(report["assessment"]["fairness"]["rejected_count"], 1);
    assert_eq!(report["baseline"]["replay"]["trace_omitted"], false);
    input["baseline_trace"] = report["baseline"]["replay"]["trace"].clone();

    let repeated = request(&mut session, &input);
    assert_eq!(repeated["report"]["baseline"]["origin"], "supplied");
    assert_eq!(repeated["report"]["assessment"], report["assessment"]);

    input["source"] = json!(format!("{FAIR_LOCK}\n"));
    let stale = request(&mut session, &input);
    assert_eq!(session.presentation_sha256(), None);
    assert_eq!(stale["ok"], false, "{stale}");
    assert_eq!(stale["error"]["kind"], "invalid_replay");
}

#[test]
fn behavior_contrast_preserves_blocked_prefix_and_work_cutoff() {
    let mut session = Session::default();
    let mut input = json!({
        "operation": "contrast", "mode": "behavior", "source": PREFIX,
        "baseline": "A", "alternative": "B", "property": "Safe",
    });
    let response = request(&mut session, &input);
    assert_eq!(response["ok"], true, "{response}");
    let report = &response["report"];
    assert_eq!(report["status"], "complete");
    let path = &report["assessment"]["path"];
    assert_eq!(path["status"], "blocked");
    assert_eq!(path["completed_steps"], 2);
    assert_eq!(path["blocked_step"]["call"], 3);
    assert_eq!(path["first_different_state"], 1);

    input["work_limit"] = json!("0");
    let limited = request(&mut session, &input);
    assert_eq!(limited["ok"], true, "{limited}");
    assert_eq!(limited["report"]["status"], "cutoff");
    assert!(limited["report"]["baseline"]["replay"].is_null());

    input["work_limit"] = json!(0);
    let invalid = request(&mut session, &input);
    assert_eq!(invalid["ok"], false, "{invalid}");
    assert_eq!(invalid["error"]["kind"], "input");
}

#[test]
fn selected_state_reports_the_last_aligned_prefix_without_inventing_a_destination() {
    let mut session = Session::default();
    let mut input = json!({
        "operation": "contrast", "mode": "behavior", "source": PREFIX,
        "baseline": "A", "alternative": "B", "property": "Safe",
        "state": 1,
    });
    let result = checked_contrast(&mut session, &input);
    let report = &result["report"];
    let selected = &report["selected_state"];
    assert_eq!(selected["state"], 1);
    assert_eq!(selected["incoming_call"]["action"], "one");
    assert_eq!(selected["alternative_reached"], true);
    assert!(selected["baseline"].is_array());
    assert_eq!(selected["baseline_omitted"], false);
    assert_eq!(
        selected["difference"],
        report["assessment"]["path"]["first_difference"]
    );

    input["state"] = json!(3);
    let result = request(&mut session, &input);
    let selected = &result["report"]["selected_state"];
    assert_eq!(selected["state"], 3);
    assert_eq!(selected["incoming_call"]["action"], "three");
    assert!(selected["baseline"].is_array());
    assert_eq!(selected["alternative_reached"], false);
    assert!(selected["difference"].is_null());

    input["state"] = json!(u32::MAX);
    let result = request(&mut session, &input);
    let selected = &result["report"]["selected_state"];
    assert!(selected["baseline"].is_null());
    assert!(selected["alternative_reached"].is_null());

    input["state"] = json!(0);
    input["work_limit"] = json!("0");
    let result = request(&mut session, &input);
    assert_eq!(result["report"]["status"], "cutoff");
    let selected = &result["report"]["selected_state"];
    assert!(selected["baseline"].is_null());
    assert!(selected["alternative_reached"].is_null());
}

#[test]
fn discovered_variables_and_aligned_observations_preserve_their_respective_orders() {
    let mut session = Session::default();
    let mut describe = json!({"operation":"describe", "source":PREFIX});
    let original = request(&mut session, &describe);
    assert!(original["report"].get("variables").is_none());
    describe["include_variables"] = json!(true);
    let expanded = request(&mut session, &describe);
    assert_eq!(expanded["report"]["variables"], json!(["phase", "bad"]));
    assert_eq!(
        expanded["report"]["description"],
        original["report"]["description"]
    );

    let mut input = json!({"operation":"contrast","mode":"behavior","source":PREFIX,
        "baseline":"A","alternative":"B","property":"Safe"});
    let plain = request(&mut session, &input);
    assert!(plain["report"].get("observables").is_none());
    input["observables"] = json!(["bad", "phase"]);
    let result = request(&mut session, &input);
    let report = &result["report"];
    assert_eq!(report["observables"], input["observables"], "{result}");
    let observations = &report["assessment"]["observations"];
    assert_eq!(observations["scheduled_states"], 4);
    assert_eq!(observations["compared_states"], 3);
    let rows = &observations["variables"];
    assert_eq!(rows[0]["name"], "bad");
    assert_eq!(rows[0]["first_different_state"], 1);
    assert_eq!(rows[0]["differing_states"], 1);
    assert_eq!(rows[0]["last_state_differs"], false);
    assert_eq!(rows[1]["name"], "phase");
    assert_eq!(rows[1]["differing_states"], 0);
    let work = |v: &Value| v["work"].as_str().unwrap().parse::<u64>().unwrap();
    assert_eq!(work(report) - work(&plain["report"]), 2 * 3);
    let mut supplied = input.clone();
    supplied["baseline_trace"] = report["baseline"]["replay"]["trace"].clone();
    supplied["state"] = json!(1);
    let detail = request(&mut session, &supplied);
    assert_eq!(detail["report"]["selected_state"]["state"], 1);
    assert_eq!(
        detail["report"]["assessment"]["observations"],
        *observations
    );
    for (limit, count) in [("0", None), ("249", Some(0)), ("287", Some(1))] {
        input["work_limit"] = json!(limit);
        let limited = request(&mut session, &input);
        let report = &limited["report"];
        assert_eq!(report["observables"], input["observables"]);
        assert_eq!(report["status"], "cutoff");
        assert_eq!(
            report["assessment"]["observations"]["compared_states"],
            json!(count)
        );
    }
    for invalid in [json!(["missing"]), json!(["phase", "phase"])] {
        input["observables"] = invalid;
        assert_eq!(request(&mut session, &input)["ok"], false);
    }
    input["observables"] = json!(vec!["phase"; 17]);
    let capped = request(&mut session, &input);
    assert_eq!(capped["error"]["message"], "observe at most 16 variables");
    let fairness = json!({"operation":"contrast","mode":"fairness","source":FAIR_LOCK,
        "baseline":"Weak","alternative":"Strong","property":"NoStarvation","observables":["phase"]});
    assert_eq!(request(&mut session, &fairness)["ok"], false);
}

#[test]
fn portable_observation_reader_accepts_every_cutoff_and_rejects_swapped_rows() {
    let mut session = Session::default();
    let mut input = json!({"operation":"contrast","mode":"behavior","source":PREFIX,
        "baseline":"A","alternative":"B","property":"Safe","observables":["bad","phase"]});
    let names = input["observables"].to_string();
    let full = request(&mut session, &input);
    let work = full["report"]["work"]
        .as_str()
        .unwrap()
        .parse::<usize>()
        .unwrap();
    assert!((1..=1000).contains(&work));
    for budget in 0..=work + 1 {
        input["work_limit"] = json!(budget.to_string());
        let result = request(&mut session, &input);
        let report = &result["report"];
        let calls = report["baseline"]["replay"]["calls"]
            .as_u64()
            .map(|n| u32::try_from(n).unwrap());
        let mut assessment = report["assessment"].clone();
        assert!(
            session.matches_observations(&names, &assessment.to_string(), calls),
            "{budget}: {result}"
        );
        if assessment["path"]["status"] == "blocked" {
            let mut changed = assessment.clone();
            changed["path"]["blocked_step"]["source_state"] = json!(0);
            assert!(!session.matches_observations(&names, &changed.to_string(), calls));
        }
        if let Some(rows) = assessment["observations"]["variables"].as_array_mut() {
            rows.swap(0, 1);
            assert!(!session.matches_observations(&names, &assessment.to_string(), calls));
        }
    }
}

#[test]
fn fairness_shortcuts_require_matching_scope_and_resolved_fixed_bindings() {
    let mut session = Session::default();
    for (source, expected) in [
        (FAIR_LOCK.to_owned(), true),
        (
            FAIR_LOCK.replace(
                "scenario Strong {\n    scope Client = {alice, bob}",
                "scenario Strong {\n    scope Client = {alice, bob, cara}",
            ),
            false,
        ),
        (
            include_str!("../../../examples/shortest-queue/shortest_queue.model").to_owned(),
            false,
        ),
    ] {
        let mut input = json!({"operation":"describe","source":source});
        let legacy = request(&mut session, &input);
        assert!(legacy["report"].get("fairness_groups").is_none());
        input["include_fairness_groups"] = json!(true);
        let described = request(&mut session, &input);
        let report = &described["report"];
        assert_eq!(report["description"], legacy["report"]["description"]);
        let queries = report["description"]["queries"].as_array().unwrap();
        let groups = report["fairness_groups"].as_array().unwrap();
        assert_eq!(groups.len(), queries.len());
        let mut temporal = queries
            .iter()
            .zip(groups)
            .filter(|(q, _)| q["kind"] == "temporal");
        let (first, group) = temporal.next().unwrap();
        assert!(group.is_number());
        let (second, other) = temporal
            .find(|(q, _)| q["property"] == first["property"])
            .unwrap();
        assert_eq!(group == other, expected);
        let contrast = request(
            &mut session,
            &json!({"operation":"contrast","mode":"fairness",
            "source":source,"baseline":first["scenario"],"alternative":second["scenario"],"property":first["property"]}),
        );
        assert_eq!(contrast["ok"], expected, "{contrast}");
    }
}
