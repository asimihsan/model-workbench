use model_workbench::{
    CheckOptions, DEFAULT_WORK_LIMIT, ExecutionMode, Outcome, check, check_with_options,
    encode_trace, prepare, replay,
};
use proptest::prelude::*;

const PARCELS: &str = include_str!("fixtures/start_choice.model");

fn exhaustive() -> CheckOptions {
    CheckOptions {
        execution: ExecutionMode::Enumerate,
        ..Default::default()
    }
}

#[test]
fn two_initial_days_allow_all_delivery_orders_under_the_default_budget() {
    let document = prepare(PARCELS).unwrap();
    let report = check(&document, "S", "NothingLost", None).unwrap();
    assert_eq!(report.outcome, Outcome::Holds);
    assert!(report.execution.direct_initialization);
    assert_eq!(report.initialization_fallback, None);
    assert_eq!((report.stats.states, report.stats.named_edges), (32, 64));
    assert!(report.stats.work < DEFAULT_WORK_LIMIT);
    let slow = check_with_options(&document, "S", "NothingLost", &exhaustive()).unwrap();
    assert_eq!(slow.outcome, Outcome::Cutoff);
    assert_eq!((slow.stats.states, slow.stats.named_edges), (2, 0));
    for limit in [report.stats.work - 1, report.stats.work] {
        let bounded = check(&document, "S", "NothingLost", Some(limit)).unwrap();
        assert_eq!(
            bounded.outcome,
            if limit == report.stats.work {
                Outcome::Holds
            } else {
                Outcome::Cutoff
            }
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    #[test]
    fn first_violation_respects_domain_order_and_remaining_constraints(
        entries in prop::collection::vec(0usize..3, 1..8),
        excluded in 0usize..3,
    ) {
        let days = ["Wed", "Mon", "Tue"];
        let names = entries.iter().map(|&i| days[i]).collect::<Vec<_>>().join(", ");
        let source = format!(r"
model Choices {{
    enum Day {{ Wed, Mon, Tue }}
    var enabled: Bool
    var day: Day
    init {{ enabled and day in {{{names}}} and not (day == {}) }}
    invariant Fail = false
    scenario S {{}}
    check Fail in S
}}", days[excluded]);
        let document = prepare(&source).unwrap();
        let direct = check(&document, "S", "Fail", None);
        let reference = check_with_options(&document, "S", "Fail", &exhaustive());
        let Some(i) = (0..3).find(|i| *i != excluded && entries.contains(i)) else {
            for error in [direct.unwrap_err(), reference.unwrap_err()] {
                prop_assert_eq!(error.kind, model_workbench::DiagnosticKind::NoInitialState);
            }
            return Ok(());
        };
        let (direct, reference) = (direct.unwrap(), reference.unwrap());
        prop_assert!(direct.execution.direct_initialization);
        prop_assert_eq!(&direct.outcome, &reference.outcome);
        prop_assert_eq!(&direct.witness, &reference.witness);

        prop_assert_eq!(&direct.outcome, &Outcome::Violation);
        let trace = encode_trace(&direct).unwrap();
        let verified = replay(&document, &trace, None).unwrap();
        prop_assert_eq!(&verified.witness.initial[1].value, &model_workbench::Value::atom("Day", days[i]));
    }
}
