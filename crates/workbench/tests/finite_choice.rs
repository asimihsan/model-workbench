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

#[test]
fn correlated_parcel_choices_complete_across_scopes() {
    for parcels in 1..=10 {
        let names = (1..=parcels)
            .map(|p| format!("P{p}"))
            .collect::<Vec<_>>()
            .join(", ");
        let source = PARCELS
            .replace("P1, P2, P3, P4", &names)
            .replace(
                "var closedDay: Day",
                "var closedDay: Day\n  var vanReady: Bool",
            )
            .replace(
                "closedDay in {Monday, Never}",
                concat!(
                    "closedDay in {Monday, Never} and vanReady in {true, false}",
                    " and (vanReady implies closedDay == Monday)",
                ),
            );
        let document = prepare(&source).unwrap();
        let report = check(&document, "S", "NothingLost", None).unwrap();
        assert!(report.execution.direct_initialization, "{parcels}");
        assert_eq!(report.outcome, Outcome::Holds, "{parcels}");
        // Independently, only three day/readiness pairs meet the constraint.
        // Within each pair any subset of parcels can be delivered, and each
        // parcel enables one delivery in half of those subsets.
        assert_eq!(report.stats.states, 3 * (1 << parcels), "{parcels}");
        assert_eq!(
            report.stats.named_edges,
            3 * parcels * (1 << (parcels - 1)),
            "{parcels}"
        );
        eprintln!("{parcels} parcels: {} work", report.stats.work);
        if parcels <= 2 {
            let independent =
                check_with_options(&document, "S", "NothingLost", &exhaustive()).unwrap();
            assert_eq!(report.outcome, independent.outcome);
            assert_eq!(report.stats.states, independent.stats.states);
            assert_eq!(report.stats.named_edges, independent.stats.named_edges);
        }
    }
}

#[test]
fn dependent_map_is_a_filter_only_with_an_independent_definition() {
    for (definition, seeds, first_y) in [("", 4, false), ("and m == {A: false, B: true}", 1, true)]
    {
        let source = format!(
            r"
model MapChoices {{
  enum Key {{ A, B }}
  var x: Bool
  var m: TotalMap<Key, Bool>
  var y: Bool
  init {{
    y in {{true, false}} and x in {{true, false}} and m == {{A: x, B: y}}
    {definition}
  }}
  invariant Pass = true
  invariant Fail = false
  scenario S {{}}
  check Pass in S
  check Fail in S
}}"
        );
        let document = prepare(&source).unwrap();
        let report = check(&document, "S", "Pass", None).unwrap();
        assert_eq!(
            report.execution.direct_initialization,
            !definition.is_empty()
        );
        assert_eq!(report.outcome, Outcome::Holds);
        assert_eq!(report.stats.states, seeds);

        let violation = check(&document, "S", "Fail", None).unwrap();
        let enumerated = check_with_options(&document, "S", "Fail", &exhaustive()).unwrap();
        assert_eq!(violation.witness, enumerated.witness);
        let verified = replay(&document, &encode_trace(&violation).unwrap(), None).unwrap();
        assert_eq!(
            verified.witness.initial[2].value,
            model_workbench::Value::Bool(first_y)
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
