use serde_json::{Value, json};

const MODEL: &str = "model Delay {
    var seen: Bool
    var scratch: Bool
    init { not seen and not scratch }
    action deliver() when true { seen := true scratch := not scratch }
    invariant Missing = not seen
    scenario Local {}
    check Missing in Local
}";

pub(super) fn fixtures(cases: &mut Vec<Value>) {
    let selection =
        json!({"scenario":"Local","property":"Missing","classes":[],"work_limit":"500000"});
    let plan = super::add(
        cases,
        json!({"operation":"inspect_reduction","source":MODEL,"request":selection}),
    );
    assert_eq!(plan["report"]["decision"]["status"], "ready", "{plan}");
    assert_eq!(
        plan["report"]["decision"]["required_state"],
        json!(["seen"])
    );
    assert_eq!(
        plan["report"]["decision"]["omitted_state"],
        json!(["scratch"])
    );

    let check = super::add(
        cases,
        json!({"operation":"check_reduced_safety","source":MODEL,"request":selection}),
    );
    assert_eq!(
        check["report"]["report"]["check"]["result"]["verdict"]["kind"], "violation",
        "{check}"
    );
    assert!(check["report"]["trace"].is_string(), "{check}");

    let mut cutoff = selection.clone();
    cutoff["work_limit"] = json!("0");
    let result = super::add(
        cases,
        json!({"operation":"inspect_reduction","source":MODEL,"request":cutoff}),
    );
    assert_eq!(result["report"]["decision"]["status"], "cutoff", "{result}");

    let mut invalid = selection;
    invalid["analysis_work_limit"] = Value::Null;
    let result = super::add(
        cases,
        json!({"operation":"inspect_reduction","source":MODEL,"request":invalid}),
    );
    assert_eq!(result["error"]["kind"], "input", "{result}");

    for (limit, status) in [("500000", "known"), ("0", "unknown")] {
        let observed = super::add(
            cases,
            json!({"operation":"inspect_property","source":MODEL,
            "scenario":"Local","property":"Missing","work_limit":limit}),
        );
        assert_eq!(
            observed["report"]["influence"]["status"], status,
            "{observed}"
        );
        if limit == "0" {
            assert_eq!(observed["report"]["influence"]["diagnostic"], "cutoff");
            assert_eq!(observed["report"]["analysis_work"], "0");
        }
    }
}
