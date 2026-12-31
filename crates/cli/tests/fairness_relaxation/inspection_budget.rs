use super::gateway;
use model_workbench_protocol::fairness::relaxation::Report;
use proptest::prelude::*;
use serde_json::{Value, json};
use std::sync::LazyLock;

static REPORT: LazyLock<Value> = LazyLock::new(|| gateway(5_000_000));
static SCHEMA: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    let schema = serde_json::from_str(include_str!(
        "../../../../schemas/fairness-relaxation-v1.json"
    ))
    .unwrap();
    jsonschema::draft202012::new(&schema).unwrap()
});

fn with_allowance(work: u64, limit: u64) -> Value {
    let mut report = REPORT.clone();
    report["inspection_work"] = json!(work.to_string());
    report["inspection_limit"] = json!(limit.to_string());
    report
}

fn verify(report: &Value) -> Result<Report, serde_json::Error> {
    Report::decode(&serde_json::to_vec(report).unwrap())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(64))]
    #[test]
    fn inspection_compares_exact_decimal_work_on_both_sides_of_equality(
        limit in prop_oneof![1_u64..u64::MAX, 1_u64..=256, (u64::MAX - 256)..u64::MAX],
    ) {
        for (work, accepted) in [(limit - 1, true), (limit, true), (limit + 1, false)] {
            let report = with_allowance(work, limit);
            prop_assert!(SCHEMA.is_valid(&report), "shape of {work} with allowance {limit}");
            prop_assert_eq!(verify(&report).is_ok(), accepted, "work {}, allowance {}", work, limit);
        }
    }
}

#[test]
fn inspection_rejects_shape_valid_overruns_without_rounding() {
    for (work, limit) in [(10, 2), (1, 0), (u64::MAX, u64::MAX - 1)] {
        let report = with_allowance(work, limit);
        SCHEMA.validate(&report).unwrap();
        let error = verify(&report).unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid relaxation identity, scope or inspection"
        );
    }
    for (work, limit) in [(0, 0), (u64::MAX - 1, u64::MAX), (u64::MAX, u64::MAX)] {
        let report = with_allowance(work, limit);
        SCHEMA.validate(&report).unwrap();
        verify(&report).unwrap();
    }
}
