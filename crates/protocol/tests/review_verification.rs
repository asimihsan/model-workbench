use model_workbench_protocol::review::verification::Verification;
use proptest::prelude::*;
use serde_json::{Value, json};

fn receipt(items: Value) -> Value {
    json!({
        "schema": "model-workbench/review-verification/v1",
        "status": "complete",
        "source_sha256": "a".repeat(64),
        "inventory_sha256": "b".repeat(64),
        "review_sha256": "c".repeat(64),
        "items": items,
    })
}

fn accepts(report: &Value) -> bool {
    Verification::decode(&serde_json::to_vec(report).unwrap()).is_ok()
}

fn projection_case(report: &Value, verification_accepted: bool) {
    println!(
        "SCHEMA_CASE {}",
        json!({
            "root": "review-verification-v1",
            "text": report.to_string(),
            "expected": true,
            "verification_accepted": verification_accepted
        })
    );
}

proptest! {
    #[test]
    fn receipt_items_follow_one_based_inventory_order(
        citations in prop::collection::vec(any::<bool>(), 1..=12),
        recordings in 0usize..=4,
        comparisons in 0usize..=4,
    ) {
        let mut kinds = vec!["check"; citations.len()];
        kinds.extend(std::iter::repeat_n("recording", recordings));
        kinds.extend(std::iter::repeat_n("temporal_comparison", comparisons));
        let items: Vec<_> = kinds.iter().enumerate().map(|(index, kind)| json!({
            "id": index + 1, "kind": kind,
            "disposition": if citations[index % citations.len()] { "cited" } else { "omitted" }
        })).collect();
        let mut report = receipt(json!(items));
        prop_assert!(accepts(&report));
        projection_case(&report, true);
        report["items"][kinds.len() - 1]["id"] = json!(kinds.len() + 1);
        prop_assert!(!accepts(&report));
        projection_case(&report, false);
    }
}

#[test]
fn invalid_receipts_do_not_claim_coverage() {
    let items = json!([
        {"id":1,"kind":"check","disposition":"cited"},
        {"id":2,"kind":"recording","disposition":"omitted"},
        {"id":3,"kind":"temporal_comparison","disposition":"cited"},
    ]);
    let valid = receipt(items.clone());
    assert!(accepts(&valid));
    for (path, value) in [
        ("/status", json!("passed")),
        ("/source_sha256", json!("unbound")),
        ("/items", json!([])),
        ("/items/0/kind", json!("recording")),
        ("/items/1/kind", json!("temporal_comparison")),
        ("/items/2/id", json!(2)),
        ("/items/2/disposition", json!("pending")),
    ] {
        let mut mutated = valid.clone();
        if path == "/items/1/kind" {
            mutated["items"][2]["kind"] = json!("recording");
        }
        *mutated.pointer_mut(path).unwrap() = value;
        assert!(!accepts(&mutated), "{path}");
    }
    let duplicate = serde_json::to_string(&valid).unwrap().replacen(
        "\"status\":",
        "\"status\":\"complete\",\"status\":",
        1,
    );
    assert!(Verification::decode(duplicate.as_bytes()).is_err());
}
