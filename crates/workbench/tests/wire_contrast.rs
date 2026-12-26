use model_workbench::wire::Session;
use serde_json::{Value, json};

const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
const PREFIX: &str = include_str!("fixtures/behavior-contrast-prefix.model");

fn request(session: &mut Session, request: &Value) -> Value {
    serde_json::from_str(&session.execute_json(&request.to_string())).unwrap()
}

#[test]
fn fairness_contrast_retains_both_verdicts_and_rejects_stale_trace() {
    let mut session = Session::default();
    let mut input = json!({
        "operation": "contrast", "mode": "fairness", "source": FAIR_LOCK,
        "baseline": "Weak", "alternative": "Strong", "property": "NoStarvation",
    });
    let response = request(&mut session, &input);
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
    let result = request(&mut session, &input);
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
