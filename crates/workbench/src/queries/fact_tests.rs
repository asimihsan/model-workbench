use std::ops::ControlFlow;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

use super::*;
use crate::{Value, prepare};

fn predicate(mask: u8, first: &str, second: &str) -> String {
    let terms = (0..4)
        .filter(|&row| mask & (1 << row) != 0)
        .map(|row| {
            let a = row & 2 != 0;
            let b = row & 1 != 0;
            format!("({first} == {a} and {second} == {b})")
        })
        .collect::<Vec<_>>();
    if terms.is_empty() {
        "false".to_owned()
    } else {
        terms.join(" or ")
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn arrangement_invariants_match_an_independent_truth_table(
        fact in 0u8..16,
        claim in 0u8..16,
    ) {
        let source = format!(
            "model Arrangements {{
                const a: Bool
                const b: Bool
                const unused: Bool
                fact Admitted = {}
                invariant Claim = {}
                scenario S {{}}
                check Claim in S
            }}",
            predicate(fact, "a", "b"),
            predicate(claim, "a", "b"),
        );
        let document = prepare(&source).unwrap();
        let first_invalid = (0..4).find(|row| (fact & !claim) & (1 << row) != 0);
        for generation in [crate::GenerationMode::Generic, crate::GenerationMode::Projected] {
            let result = check_with_options(&document, "S", "Claim", &crate::CheckOptions {
                generation,
                ..Default::default()
            });
            if fact == 0 {
                prop_assert_eq!(result.unwrap_err().kind, DiagnosticKind::NoInstance);
            } else {
                let report = result.unwrap();
                prop_assert_eq!(report.stats.transition_work, 0);
                prop_assert!(report.witness.is_none());
                if let Some(row) = first_invalid {
                    prop_assert_eq!(report.outcome, Outcome::Violation);
                    let bindings = report.instance.unwrap().bindings;
                    prop_assert_eq!(&bindings[0].value, &Value::Bool(row & 2 != 0));
                    prop_assert_eq!(&bindings[1].value, &Value::Bool(row & 1 != 0));
                    prop_assert_eq!(&bindings[2].value, &Value::Bool(false));
                    if generation == crate::GenerationMode::Projected {
                        prop_assert_eq!(report.coverage, crate::Coverage::Projected);
                    }
                } else {
                    prop_assert_eq!(report.outcome, Outcome::Holds);
                    prop_assert!(report.instance.is_none());
                }
            }
        }
    }

    #[test]
    fn projected_facts_preserve_the_ordered_truth_table(
        first in 0u8..16,
        second in 0u8..16,
        first_reads_suffix in any::<bool>(),
    ) {
        let source = format!(
            "model Facts {{
                const a: Bool
                const fixed: Bool
                const b: Bool
                const c: Bool
                fn first(): Bool = fixed and ({})
                fact First = first()
                fact Second = {}
                predicate Match = true
                scenario S {{ bind fixed = true }}
                find instance Match in S
            }}",
            predicate(first, "a", if first_reads_suffix { "c" } else { "b" }),
            predicate(second, "b", "c"),
        );
        let document = prepare(&source).unwrap();
        let selected = elaborate(document.tree.root(), "S", "Match").unwrap();
        let SelectedQuery::Structural { model, .. } = &selected.plan else {
            panic!("expected structural query");
        };
        let mut actual = Vec::new();
        let result = model.visit_admissible(&core::Meter::new(None), |values| {
            let named = report::instance(&selected, values.to_vec());
            let read = |name| {
                named.bindings.iter().find(|binding| binding.name == name).unwrap().value
                    == Value::Bool(true)
            };
            actual.push((read("a"), read("b"), read("c")));
            Ok(ControlFlow::<()>::Continue(()))
        }).unwrap();
        prop_assert!(result.is_continue());
        let expected: Vec<_> = (0..8)
            .filter_map(|row| {
                let a = row >> 2;
                let b = (row >> 1) & 1;
                let c = row & 1;
                let other = if first_reads_suffix { c } else { b };
                let accepts = first & (1 << (2 * a + other)) != 0
                    && second & (1 << (2 * b + c)) != 0;
                accepts.then_some((a != 0, b != 0, c != 0))
            })
            .collect();
        prop_assert_eq!(actual, expected);
    }
}

#[test]
fn memo_respects_eager_argument_errors_and_ordered_fact_short_circuiting() {
    let source = "model Facts {
        const gate: Bool
        const trailing: Bool
        const empty: Seq<Bool, 1>
        fn ignore(value: Bool): Bool = true
        fact Argument = ignore(if gate then head(empty) else false)
        predicate Match = false
        scenario S { bind empty = [] }
        find instance Match in S
    }";
    let document = prepare(source).unwrap();
    let error = check(&document, "S", "Match", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Evaluation);
    assert!(error.message.contains("EmptyHead"));

    let source = source.replace(
        "fact Argument",
        "fact Guard = not gate\n        fact Argument",
    );
    let document = prepare(&source).unwrap();
    let report = check(&document, "S", "Match", None).unwrap();
    assert_eq!(report.outcome, Outcome::InstanceNotFound);
    assert_eq!(report.stats.candidates_started, 3);
    assert_eq!(report.stats.admissible_instances, 2);
    let cutoff = check(&document, "S", "Match", Some(report.stats.work - 1)).unwrap();
    assert_eq!(cutoff.outcome, Outcome::Cutoff);
}

#[test]
fn rejected_prefix_preserves_earlier_fact_errors_on_later_axes() {
    let source = "model Facts {
        const leading: Bool
        const trailing: Bool
        const empty: Seq<Bool, 1>
        fact Earlier = if trailing then head(empty) else true
        fact Reject = leading
        predicate Any = true
        scenario S { bind empty = [] }
        find instance Any in S
    }";
    let document = prepare(source).unwrap();
    let error = check(&document, "S", "Any", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Evaluation);
    assert!(error.message.contains("EmptyHead"));
}
