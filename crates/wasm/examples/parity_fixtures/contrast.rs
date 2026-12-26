use super::{Value, add, json};

const PREFIX: &str =
    include_str!("../../../workbench/tests/fixtures/behavior-contrast-prefix.model");

pub(super) fn fixtures(cases: &mut Vec<Value>, lock: &str) {
    let mut fairness = json!({
        "operation": "contrast", "mode": "fairness", "source": lock,
        "baseline": "Weak", "alternative": "Strong", "property": "NoStarvation", "state": 0,
    });
    let report = add(cases, fairness.clone());
    assert_eq!(
        report["report"]["assessment"]["disposition"],
        "excluded_by_fairness"
    );
    assert_eq!(
        report["report"]["selected_state"]["alternative_reached"],
        true
    );
    fairness["baseline_trace"] = report["report"]["baseline"]["replay"]["trace"].clone();
    let selected = add(cases, fairness.clone());
    assert_eq!(selected["report"]["baseline"]["origin"], "supplied");
    assert_eq!(
        selected["report"]["assessment"],
        report["report"]["assessment"]
    );
    fairness["source"] = json!(format!("{lock}\n"));
    assert_eq!(add(cases, fairness)["error"]["kind"], "invalid_replay");

    let mut behavior = json!({
        "operation": "contrast", "mode": "behavior", "source": PREFIX,
        "baseline": "A", "alternative": "B", "property": "Safe",
    });
    let report = add(cases, behavior.clone());
    assert_eq!(report["report"]["assessment"]["path"]["status"], "blocked");
    assert_eq!(
        report["report"]["assessment"]["path"]["blocked_step"]["call"],
        3
    );

    for (state, reached) in [(1, true), (3, false)] {
        behavior["state"] = json!(state);
        let observed = add(cases, behavior.clone());
        let selected = &observed["report"]["selected_state"];
        assert_eq!(selected["state"], state);
        assert_eq!(selected["alternative_reached"], reached);
        assert!(selected["baseline"].is_array());
        assert_eq!(selected["difference"].is_object(), reached);
    }
    let large = PREFIX.replace("bad", &"b".repeat(30_000)).replace(
        "  init {",
        &format!(
            "  var {}: Bool\n  init {{ not {} and",
            "p".repeat(36_000),
            "p".repeat(36_000)
        ),
    );
    let response = add(
        cases,
        json!({
            "operation": "contrast", "mode": "behavior", "source": large,
            "baseline": "A", "alternative": "B", "property": "Safe", "state": 1,
        }),
    );
    assert_eq!(response["ok"], true, "{response}");
    let state = &response["report"]["selected_state"];
    assert_eq!(state["alternative_reached"], true);
    assert_eq!(state["baseline_omitted"], true);
    assert!(state["baseline"].is_null());
    assert_eq!(state["difference"]["omitted"], 1);

    behavior["state"] = json!(0);
    behavior["work_limit"] = json!("0");
    let cutoff = add(cases, behavior.clone());
    assert_eq!(cutoff["report"]["status"], "cutoff");
    assert!(cutoff["report"]["selected_state"]["alternative_reached"].is_null());
    behavior["work_limit"] = json!(0);
    assert_eq!(add(cases, behavior)["error"]["kind"], "input");
}
