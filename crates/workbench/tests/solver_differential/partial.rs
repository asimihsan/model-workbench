//! Partial operations must preserve reachability and evaluation errors under auto.

use std::fmt::Write as _;

use model_workbench::{
    CheckOptions, DiagnosticKind, Outcome, SolverEngine, SolverMode, SolverSelectionReason,
    SolverVerdict, check_instance, check_with_verified_solver, prepare,
};
use proptest::{prelude::*, test_runner::TestCaseResult};

const LIMIT: u64 = 100_000;

fn source(capacity: usize, size: usize, append: bool, wrapped: bool, evaluate: bool) -> String {
    let mut axes = String::new();
    // Keep these choices free so the planner must try lowering.
    for index in 0..13 {
        writeln!(axes, "const option{index}: Bool").unwrap();
    }
    let queue = vec!["Only"; size].join(", ");
    let operand = if append {
        "head(append(q, Only))"
    } else {
        "head(q)"
    };
    let body = if wrapped {
        format!("Wrap({operand}) == Wrap(Only)")
    } else {
        format!("match {operand} {{ Only => true }}")
    };
    format!(
        "model Partial {{
            enum Unit {{ Only }}
            enum Wrapped {{ Wrap(Unit) }}
            {axes}
            const q: Seq<Unit, {capacity}>
            const evaluate: Bool
            predicate Goal = if evaluate then ({body}) else true
            scenario S {{
                bind q = [{queue}]
                bind evaluate = {evaluate}
            }}
            find instance Goal in S
        }}"
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn automatic_selection_preserves_partial_singleton_operations(
        capacity in 1usize..=2,
        size in 0usize..=2,
        append in any::<bool>(),
        wrapped in any::<bool>(),
        evaluate in any::<bool>(),
    ) {
        compare(capacity, size.min(capacity), append, wrapped, evaluate)?;
    }
}

#[test]
fn both_partial_operations_have_fixed_error_and_short_circuit_controls() {
    for (size, append, wrapped) in [(0, false, true), (1, true, false)] {
        for evaluate in [false, true] {
            compare(1, size, append, wrapped, evaluate).unwrap();
        }
    }
}

fn compare(
    capacity: usize,
    size: usize,
    append: bool,
    wrapped: bool,
    evaluate: bool,
) -> TestCaseResult {
    let error = if evaluate && append && size == capacity {
        Some("SequenceFull")
    } else if evaluate && !append && size == 0 {
        Some("EmptyHead")
    } else {
        None
    };
    let model = source(capacity, size, append, wrapped, evaluate);
    let document = prepare(&model).unwrap();
    let check = |mode, work_limit| {
        check_with_verified_solver(
            &document,
            "S",
            "Goal",
            &CheckOptions {
                work_limit: Some(work_limit),
                ..Default::default()
            },
            Some(mode),
        )
    };

    // The forced backend cannot represent the partial expression, while
    // automatic selection must consult the original evaluator.
    prop_assert_eq!(
        check(SolverMode::Owned, LIMIT).unwrap_err().kind,
        DiagnosticKind::Unsupported,
    );
    let automatic = check(SolverMode::Auto, LIMIT);
    let exhaustive = check(SolverMode::Exhaustive, LIMIT);
    if let Some(expected) = error {
        let automatic = automatic.unwrap_err();
        let exhaustive = exhaustive.unwrap_err();
        prop_assert_eq!(automatic.kind, DiagnosticKind::Evaluation);
        prop_assert!(automatic.message.contains(expected), "{automatic}");
        prop_assert_eq!(automatic.message, exhaustive.message);
        prop_assert_eq!(automatic.span, exhaustive.span);
    } else {
        let automatic = automatic.unwrap();
        let exhaustive = exhaustive.unwrap();
        prop_assert_eq!(automatic.solver.selected, SolverEngine::Exhaustive);
        prop_assert_eq!(
            automatic.solver.reason,
            SolverSelectionReason::UnsupportedExpression
        );
        prop_assert_eq!(
            automatic.verdict(),
            SolverVerdict::Query(Outcome::InstanceFound)
        );
        prop_assert_eq!(automatic.verdict(), exhaustive.verdict());
        let witness = automatic.instance().expect("typed witness");
        let replay = check_instance(&document, "S", "Goal", witness, Some(LIMIT)).unwrap();
        prop_assert_eq!(replay.outcome, Outcome::InstanceFound);
    }
    let cutoff = check(SolverMode::Auto, 0).unwrap();
    prop_assert_eq!(
        cutoff.solver.reason,
        SolverSelectionReason::UnsupportedExpression
    );
    prop_assert_eq!(cutoff.verdict(), SolverVerdict::Query(Outcome::Cutoff));
    prop_assert!(cutoff.instance().is_none());
    Ok(())
}
