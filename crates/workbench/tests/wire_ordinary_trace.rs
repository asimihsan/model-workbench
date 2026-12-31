use model_workbench::wire::Session;
use proptest::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn hash(input: &str) -> String {
    use std::fmt::Write as _;
    let mut result = String::with_capacity(64);
    for byte in Sha256::digest(input) {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn receipt(
    session: &mut Session,
    source: &str,
    scenario: &str,
    property: &str,
    budget: u64,
) -> Value {
    let mut query = json!({
        "operation":"check", "source":source, "scenario":scenario, "property":property,
        "options":{"work_limit":budget.to_string()}
    });
    let full: Value = serde_json::from_str(&session.execute_json(&query.to_string())).unwrap();
    assert_eq!(full["ok"], true, "{full}");
    assert!(session.presentation_sha256().is_none());
    query["include_trace"] = json!(true);
    let raw = session.execute_json(&query.to_string());
    let digest = hash(&raw);
    assert_eq!(session.presentation_sha256(), Some(digest));
    let compact: Value = serde_json::from_str(&raw).unwrap();
    let row = &compact["report"];
    assert_eq!(row["kind"], "check_trace_v1");
    assert_eq!(row["source_sha256"], hash(source));
    assert_eq!(row["work_limit"], budget.to_string());
    for key in ["selection", "outcome", "stats", "execution", "trace"] {
        assert_eq!(row.get(key).unwrap(), &full["report"][key]);
    }
    for key in ["instance", "instance_artifact", "witness", "lasso"] {
        assert!(row.get(key).is_none());
    }
    assert_eq!(row["trace_sha256"], json!(row["trace"].as_str().map(hash)));
    if let Some(trace) = row["trace"].as_str() {
        let replay =
            json!({"operation":"replay","source":source,"trace":trace,"work_limit":"5000000"});
        let answer: Value =
            serde_json::from_str(&session.execute_json(&replay.to_string())).unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
        for key in ["selection", "witness", "lasso"] {
            assert_eq!(answer["report"][key], full["report"][key]);
        }
    }
    session.execute_json("{}");
    assert!(session.presentation_sha256().is_none());
    compact
}

#[test]
fn exact_rollback_boundary_and_temporal_loop() {
    let mut session = Session::default();
    let source = include_str!("../../../examples/rollback/rollback.model");
    for (limit, expected) in [(1443, "cutoff"), (1444, "violation")] {
        let answer = receipt(
            &mut session,
            source,
            "reorderable",
            "ConvergedWhenQuiescent",
            limit,
        );
        assert_eq!(answer["report"]["outcome"], expected);
    }
    let lock = include_str!("../../../examples/fair-lock/fair_lock.model");
    let answer = receipt(&mut session, lock, "Weak", "NoStarvation", 5000000);
    assert_eq!(answer["report"]["outcome"], "violation");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn trace_export_preserves_work_and_replays_each_generated_failure(
        enabled in any::<bool>(), initial in any::<bool>(), budget in 0u64..300,
    ) {
        let source = format!("model Switch {{
            var on: Bool
            init {{ on == {initial} }}
            action flip() when {enabled} {{ on := not on }}
            invariant Stable = on == {initial}
            scenario S {{}}
            check Stable in S
        }}");
        let result = receipt(&mut Session::default(), &source, "S", "Stable", budget);
        let row = &result["report"];
        if row["outcome"] != "cutoff" {
            prop_assert_eq!(&row["outcome"], if enabled { "violation" } else { "holds" });
            prop_assert_eq!(row["trace"].is_string(), enabled);
        }
    }
}
