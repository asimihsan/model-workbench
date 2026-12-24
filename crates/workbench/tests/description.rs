use model_workbench::{DiagnosticKind, QueryKind, describe, prepare, wire};
use model_workbench_syntax::SOURCE_BYTE_LIMIT;
use serde_json::json;

const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

#[test]
fn choices_preserve_declared_associations_and_source_order() {
    let description = describe(&prepare(LOCK).unwrap()).unwrap();
    assert_eq!(description.model, "FairLock");
    let choices: Vec<_> = description
        .queries
        .iter()
        .map(|q| (q.scenario.as_str(), q.property.as_str(), q.kind))
        .collect();
    assert_eq!(
        choices,
        [
            ("Weak", "BothWaiting", QueryKind::Reachable),
            ("Weak", "MutualExclusion", QueryKind::Invariant),
            ("Strong", "MutualExclusion", QueryKind::Invariant),
            ("Weak", "NoStarvation", QueryKind::Temporal),
            ("Strong", "NoStarvation", QueryKind::Temporal),
        ]
    );
    let response: serde_json::Value = serde_json::from_str(&wire::execute_json(
        &json!({"operation":"describe", "source":LOCK}).to_string(),
    ))
    .unwrap();
    assert_eq!(response["ok"], true);
    assert_eq!(response["report"]["kind"], "description");
    assert_eq!(
        response["report"]["description"],
        serde_json::to_value(description).unwrap()
    );
}

#[test]
fn invalid_associations_and_wrong_query_kinds_are_diagnostics() {
    for source in [
        LOCK.replace(
            "check MutualExclusion in Strong",
            "find reachable MutualExclusion in Strong",
        ),
        LOCK.replace(
            "find reachable BothWaiting in Weak",
            "find reachable Missing in Weak",
        ),
        LOCK.replace(
            "find reachable BothWaiting in Weak",
            "find reachable BothWaiting in Missing",
        ),
    ] {
        assert_eq!(
            describe(&prepare(&source).unwrap()).unwrap_err().kind,
            DiagnosticKind::Input
        );
    }
}

#[test]
fn description_never_searches_or_claims_semantic_type_validation() {
    let source = LOCK.replace("phase[c] == Idle", "phase[c] == true");
    assert_eq!(
        describe(&prepare(&source).unwrap()).unwrap().queries.len(),
        5
    );
    let oversized = "x".repeat(SOURCE_BYTE_LIMIT + 1);
    let response: serde_json::Value = serde_json::from_str(&wire::execute_json(
        &json!({"operation":"describe", "source": oversized}).to_string(),
    ))
    .unwrap();
    assert_eq!(response["error"]["kind"], "cutoff");
}
