use model_workbench::{DiagnosticKind, QueryKind, describe, prepare, wire};
use model_workbench_protocol::{
    check::v2::BatchFilters,
    wire::describe::{DescribeArguments, DescribeRequest},
};
use model_workbench_syntax::SOURCE_BYTE_LIMIT;
use serde_json::json;
use sha2::{Digest, Sha256};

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

#[test]
fn describe_field_and_receipt_policy_covers_every_option_combination() {
    let mut session = wire::Session::default();
    // All six switches are independent. Cover their complete finite input domain.
    for bits in 0..64_u8 {
        let has = |bit: u8| bits & (1_u8 << bit) != 0_u8;
        let filters = if has(5) {
            BatchFilters {
                scenarios: vec!["Strong".into()],
                properties: vec!["NoStarvation".into()],
            }
        } else {
            BatchFilters::default()
        };
        let request = DescribeRequest::Describe(DescribeArguments {
            source: LOCK.into(),
            include_variables: has(0),
            include_fairness_groups: has(1),
            include_reduction_choices: has(2),
            include_locations: has(3),
            include_action_locations: has(4),
            filters,
        });
        let raw = session.execute_json(&serde_json::to_string(&request).unwrap());
        let sorted: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            sorted["ok"], true,
            "{bits:06b} did not produce a report: {raw}"
        );
        let report = &sorted["report"];
        assert_eq!(report["kind"], "description");
        assert_eq!(
            report["description"]["queries"].as_array().unwrap().len(),
            5
        );
        assert_eq!(report.get("variables").is_some(), has(0));
        assert_eq!(report.get("fairness_groups").is_some(), has(1));
        assert_eq!(report.get("reduction_choices").is_some(), has(2));
        assert_eq!(
            report["locations"]["schema"].as_str(),
            if has(4) {
                Some("model-workbench/editor-locations/v2")
            } else if has(3) {
                Some("model-workbench/editor-locations/v1")
            } else {
                None
            },
        );
        assert_eq!(
            report
                .get("selection")
                .map(|selection| &selection["indices"]),
            has(5).then(|| json!([4])).as_ref(),
        );
        assert_eq!(
            session.presentation_sha256(),
            (has(1) || has(2)).then(|| {
                Sha256::digest(raw.as_bytes())
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()
            }),
        );
        assert_eq!(raw, sorted.to_string());
    }
}
