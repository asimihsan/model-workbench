//! Set literals union all their elements, including coinciding symbolic rows.

use model_workbench::{
    CheckOptions, DiagnosticKind, Outcome, SolverEngine, SolverMode, SolverSelectionReason,
    SolverVerdict, check_with_verified_solver, prepare,
};

const SOURCE: &str = "model Routes {
    sig Editor
    sig Hub
    const first: Hub
    const second: Hub
    const expected: Rel<Editor, Hub>
    const routes: Rel<Editor, Hub>
    fact FixedTable = routes == {(alice, h0), (alice, h1)}
    fact FirstChoice = first == h0
    fact SecondChoice = second == h0
    invariant Exact = {(alice, h0), (alice, first), (alice, second), (alice, h0)} == expected
    scenario S {
        scope Editor = {alice}
        scope Hub = {h0, h1, h2}
        bind expected = {(alice, h0)}
    }
    check Exact in S
}";

#[test]
fn fixed_and_symbolic_set_literals_agree_with_exact_source_value_sets() {
    for first in 0..3 {
        for second in 0..3 {
            let expected = (0..3)
                .filter(|&hub| hub == 0 || hub == first || hub == second)
                .map(|hub| format!("(alice, h{hub})"))
                .collect::<Vec<_>>()
                .join(", ");
            for corrected in [true, false] {
                let table = if corrected { &expected } else { "(alice, h1)" };
                let source = SOURCE
                    .replace("first == h0", &format!("first == h{first}"))
                    .replace("second == h0", &format!("second == h{second}"))
                    .replace(
                        "expected = {(alice, h0)}",
                        &format!("expected = {{{table}}}"),
                    );
                let document = prepare(&source).unwrap();
                let outcome = if corrected {
                    Outcome::Holds
                } else {
                    Outcome::Violation
                };
                for mode in [SolverMode::Exhaustive, SolverMode::Owned] {
                    let report = check_with_verified_solver(
                        &document,
                        "S",
                        "Exact",
                        &CheckOptions::default(),
                        Some(mode),
                    )
                    .unwrap();
                    assert_eq!(
                        report.verdict(),
                        SolverVerdict::Query(outcome),
                        "{first}, {second}"
                    );
                }
            }
        }
    }
}

#[test]
fn automatic_set_literal_lowering_keeps_eager_element_errors() {
    let axes = (0..13)
        .map(|index| format!("const axis{index}: Bool\n"))
        .collect::<String>();
    let source = format!(
        "model PartialLiteral {{
            enum Item {{ A }}
            {axes}
            const empty: Seq<Item, 1>
            const item: Item
            predicate Goal = item in {{item, head(empty)}}
            scenario S {{ bind empty = [] bind item = A }}
            find instance Goal in S
        }}"
    );
    let document = prepare(&source).unwrap();
    let check = |mode| {
        check_with_verified_solver(&document, "S", "Goal", &CheckOptions::default(), Some(mode))
    };
    assert_eq!(
        check(SolverMode::Owned).unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
    for mode in [SolverMode::Auto, SolverMode::Exhaustive] {
        let error = check(mode).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Evaluation);
        assert!(error.message.contains("EmptyHead"), "{error:?}");
    }

    // A supported replacement must actually select the owned path under Auto.
    let total = prepare(&source.replace("head(empty)", "item")).unwrap();
    let report = check_with_verified_solver(
        &total,
        "S",
        "Goal",
        &CheckOptions::default(),
        Some(SolverMode::Auto),
    )
    .unwrap();
    assert_eq!(report.solver.selected, SolverEngine::Owned);
    assert_eq!(
        report.solver.reason,
        SolverSelectionReason::SupportedStructuralQuery
    );
    assert_eq!(
        report.verdict(),
        SolverVerdict::Query(Outcome::InstanceFound)
    );
}
