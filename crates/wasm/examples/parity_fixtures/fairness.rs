use serde_json::{Value, json};

pub(super) fn fixtures(cases: &mut Vec<Value>, lock: &str) {
    let source = lock.replace(
        "assume all c in Client: strong_fair(acquire(c))",
        "assume Acquisition: all c in Client: strong_fair(acquire(c))",
    );
    let pinned = super::add(
        cases,
        json!({
            "operation":"check_verified","source":source,"scenario":"Weak","property":"NoStarvation",
            "solver":"exhaustive","options":{"work_limit":"500000"}
        }),
    );
    assert_eq!(
        pinned["report"]["result"]["verdict"], "violation",
        "{pinned}"
    );
    let pin = pinned["report"]["instance_artifact"]
        .as_str()
        .expect("verified violation supplies a pin");

    for (operation, kind) in [
        ("inspect_fairness", "fairness_assumptions_v1"),
        ("compare_fairness", "fairness_comparison_v1"),
        ("relax_fairness", "fairness_relaxation_v1"),
    ] {
        let mut input = json!({
            "operation":operation,"source":source,"property":"NoStarvation","work_limit":"500000"
        });
        if operation == "compare_fairness" {
            input["scenarios"] = json!(["Weak", "Strong"]);
            input["coordinates"] = json!([[0], [1]]);
            input["reuse_graph"] = json!(false);
        } else {
            input["scenario"] = json!("Strong");
        }
        let report = super::add(cases, input.clone());
        assert_eq!(report["report"]["kind"], kind, "{report}");

        input["instance"] = json!(pin);
        if operation == "relax_fairness" {
            input["evidence_row"] = json!(2);
        }
        let report = super::add(cases, input.clone());
        assert_eq!(report["report"]["kind"], kind, "{report}");
        if operation == "relax_fairness" {
            assert_eq!(report["report"]["selected_evidence"]["ordinal"], 2);
        }

        input["instance"] = Value::Null;
        let error = super::add(cases, input);
        assert_eq!(error["error"]["kind"], "input", "{error}");
    }
}
