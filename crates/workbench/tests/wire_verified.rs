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
