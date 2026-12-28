use model_workbench_protocol::check::v2::{Basis, CheckResultV2, Evidence, Verdict};
use serde_json::{Value, json, to_vec};

fn checked_target() -> Value {
    json!({
        "source_sha256": "a".repeat(64),
        "selection": {"model": "Policy", "scenario": "S", "property": "Safe", "scope": {}, "bindings": []},
        "solver": {"requested": "auto", "selected": "owned", "reason": "supported_structural_query"},
        "verdict": "holds",
        "expectation": "holds",
        "judgement": "met",
        "instance": {"scope": {}, "bindings": []},
        "work_limit": "9007199254740993",
        "evidence": {
            "kind": "structural_sat",
            "basis": {"kind": "checked_contradiction", "phase": "target"},
            "work": {
                "budget": {"kind": "verified", "version": 1, "used": "20"},
                "target": {"limit": "9007199254740993", "used": "12"},
                "facts": {"limit": "9007199254740981", "used": "3"},
                "typed_verification": {"limit": "9007199254740978", "used": "2"},
                "proof_verification": {"limit": "9007199254740976", "used": "3"}
            }
        }
    })
}

#[test]
fn external_consumer_reads_a_checked_claim_with_full_width_work() {
    let wire = checked_target();
    let report = CheckResultV2::decode(&to_vec(&wire).unwrap()).unwrap();
    assert_eq!(report.verdict, Verdict::Holds);
    assert_eq!(report.work_limit.0, 9_007_199_254_740_993);
    let Evidence::StructuralSat(evidence) = &report.evidence else {
        panic!("expected structural SAT evidence");
    };
    assert!(matches!(evidence.basis, Basis::CheckedContradiction { .. }));
    assert_eq!(serde_json::to_value(report).unwrap(), wire);
}

#[test]
fn rejects_inconsistent_evidence_and_invalid_encoding() {
    for (path, replacement) in [
        ("/verdict", json!("unknown")),
        ("/solver/selected", json!("exhaustive")),
        ("/solver/requested", json!("exhaustive")),
        ("/solver/reason", json!("temporal_query")),
        ("/instance/scope", json!({"Role": ["Guest"]})),
        ("/judgement", json!("unresolved")),
        ("/instance", Value::Null),
        ("/evidence/basis/phase", json!("facts")),
        ("/evidence/work/proof_verification", Value::Null),
        ("/evidence/work/budget/used", json!("21")),
        ("/evidence/work/budget/used", json!("020")),
        ("/evidence/work/budget/version", json!(2)),
        ("/evidence/work/target/limit", json!("100")),
        ("/evidence/work/target/used", json!("9007199254740994")),
        ("/evidence/work/typed_verification", Value::Null),
        ("/selection", json!(["Policy", "S", "Safe", {}, []])),
    ] {
        let mut report = checked_target();
        *report.pointer_mut(path).unwrap() = replacement;
        assert!(
            CheckResultV2::decode(&to_vec(&report).unwrap()).is_err(),
            "{path}"
        );
    }

    let duplicate = serde_json::to_string(&checked_target()).unwrap().replacen(
        r#""used":"12""#,
        r#""used":"12","used":"12""#,
        1,
    );
    assert!(CheckResultV2::decode(duplicate.as_bytes()).is_err());
}

#[test]
fn proof_work_alone_cannot_support_a_definitive_target_claim() {
    let mut report = checked_target();
    let work = &mut report["evidence"]["work"];
    work["target"] = Value::Null;
    work["facts"] = Value::Null;
    work["typed_verification"] = Value::Null;
    work["budget"]["used"] = json!("3");
    work["proof_verification"]["limit"] = json!("9007199254740993");
    assert!(CheckResultV2::decode(&to_vec(&report).unwrap()).is_err());
}

#[test]
fn conflicting_bindings_cannot_support_an_instance_claim() {
    let mut report = checked_target();
    let assigned = json!({"name": "publish", "value": {"kind": "bool", "value": true}});
    let conflicting = json!({"name": "publish", "value": {"kind": "bool", "value": false}});
    report["selection"]["bindings"] = json!([assigned.clone()]);
    report["instance"]["bindings"] = json!([assigned.clone()]);
    CheckResultV2::decode(&to_vec(&report).unwrap()).unwrap();
    report["instance"]["bindings"] = json!([assigned, conflicting]);
    assert!(CheckResultV2::decode(&to_vec(&report).unwrap()).is_err());
}
