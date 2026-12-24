use model_workbench::*;

const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

#[test]
fn six_client_relational_lock_exhausts_below_one_million_work() {
    let source = LOCK.replace("scope Client = {alice, bob}", "scope Client = exactly 6");
    let report = check(&prepare(&source).unwrap(), "Weak", "MutualExclusion", None).unwrap();
    assert_eq!(report.outcome, Outcome::Holds);
    assert_eq!(
        (report.stats.states, report.stats.named_edges),
        (256, 1_056)
    );
    assert!(report.stats.work <= 1_000_000, "{}", report.stats.work);
    assert!(report.execution.direct_initialization);
    assert_eq!(report.execution.direct_actions, 1);
}

#[test]
fn auto_and_enumerate_keep_finite_and_fair_lasso_artifacts_identical() {
    let document = prepare(LOCK).unwrap();
    for (scenario, property) in [
        ("Weak", "BothWaiting"),
        ("Weak", "NoStarvation"),
        ("Strong", "NoStarvation"),
    ] {
        let auto = check(&document, scenario, property, None).unwrap();
        let generic = check_with_options(
            &document,
            scenario,
            property,
            &CheckOptions {
                execution: ExecutionMode::Enumerate,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(auto.outcome, generic.outcome);
        assert_eq!(auto.witness, generic.witness);
        assert_eq!(auto.lasso, generic.lasso);
        assert_eq!(auto.stats.states, generic.stats.states);
        assert_eq!(auto.stats.named_edges, generic.stats.named_edges);
        assert!(!generic.execution.direct_initialization);
        assert_eq!(generic.execution.direct_actions, 0);
        if let Some(witness) = &auto.witness {
            let bytes = encode_trace(&auto).unwrap();
            assert_eq!(bytes, encode_trace(&generic).unwrap());
            assert_eq!(&replay(&document, &bytes, None).unwrap().witness, witness);
        }
    }
}

#[test]
fn wire_execution_policy_is_strict_and_reports_certified_paths() {
    for (mode, direct) in [("auto", true), ("enumerate", false)] {
        let response: serde_json::Value = serde_json::from_str(&wire::execute_json(
            &serde_json::json!({
                "operation":"check","source":LOCK,"scenario":"Weak","property":"BothWaiting",
                "options":{"execution":mode}
            })
            .to_string(),
        ))
        .unwrap();
        assert_eq!(response["ok"], true);
        assert_eq!(response["report"]["execution"]["mode"], mode);
        assert_eq!(
            response["report"]["execution"]["direct_initialization"],
            direct
        );
    }
    let response: serde_json::Value = serde_json::from_str(&wire::execute_json(
        &serde_json::json!({
            "operation":"check","source":LOCK,"scenario":"Weak","property":"BothWaiting",
            "options":{"execution":"guess"}
        })
        .to_string(),
    ))
    .unwrap();
    assert_eq!(response["ok"], false);
}
