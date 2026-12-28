use model_workbench_core::*;

fn bit(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn current(index: usize) -> Expr {
    Expr::Read(Read::Current(index))
}

fn not(expr: Expr) -> Expr {
    Expr::Not(Box::new(expr))
}

fn update(name: &str, guard: Expr, field: usize, value: bool) -> Action {
    Action {
        name: name.into(),
        parameters: vec![],
        step: Step::Update {
            guard,
            writes: vec![(field, bit(value))],
        },
    }
}

fn concrete(backward: bool, forgets: bool) -> CheckedTemplate {
    Template {
        constants: vec![],
        variables: vec![Sort::Bool, Sort::Bool],
        facts: vec![],
        init: Expr::And(vec![not(current(0)), not(current(1))]),
        actions: vec![
            update("advance", not(current(0)), 0, true),
            update(
                "forget",
                Expr::And(vec![bit(forgets), current(0), not(current(1))]),
                1,
                true,
            ),
            update(
                "regress",
                Expr::And(vec![bit(backward), current(0)]),
                0,
                false,
            ),
        ],
    }
    .check()
    .unwrap()
}

fn abstraction(initially_at_end: bool) -> CheckedTemplate {
    Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: Expr::Eq(Box::new(current(0)), Box::new(bit(initially_at_end))),
        actions: vec![Action {
            name: "set".into(),
            parameters: vec![Sort::Bool],
            step: Step::Update {
                guard: Expr::And(vec![not(current(0)), Expr::Read(Read::Binding(0))]),
                writes: vec![(0, Expr::Read(Read::Binding(0)))],
            },
        }],
    }
    .check()
    .unwrap()
}

fn mapping() -> RefinementMapping {
    RefinementMapping {
        fields: vec![0],
        actions: vec![
            RefinementAction::Named {
                action: 0,
                arguments: vec![RefinementArgument::TargetField(0)],
                allow_stutter: false,
            },
            RefinementAction::Stutter,
            RefinementAction::Stutter,
        ],
    }
}

#[test]
fn refinement_checks_three_independent_obligations_and_keeps_shortest_prefixes() {
    let model = |backward, forgets, initially_at_end, limit| {
        check_refinement(
            RefinementModel {
                model: &concrete(backward, forgets),
                constants: &[],
                invariant: &Query::Invariant(not(current(1))),
            },
            RefinementModel {
                model: &abstraction(initially_at_end),
                constants: &[],
                invariant: &Query::Invariant(bit(true)),
            },
            &mapping(),
            &Meter::new(limit),
        )
    };
    for backward in [false, true] {
        for forgets in [false, true] {
            for wrong_initial in [false, true] {
                let report = model(backward, forgets, wrong_initial, None).unwrap();
                assert_eq!(report.initial.count, u64::from(wrong_initial));
                assert_eq!(
                    report.transitions.count,
                    if backward { 1 + u64::from(forgets) } else { 0 }
                );
                assert_eq!(
                    report.safety.count,
                    if forgets { 1 + u64::from(backward) } else { 0 }
                );
                for (failure, expected) in [
                    (&report.initial, vec![]),
                    (&report.transitions, vec!["advance", "regress"]),
                    (&report.safety, vec!["advance", "forget"]),
                ] {
                    assert_eq!(failure.first.is_some(), failure.count != 0);
                    if let Some(prefix) = &failure.first {
                        assert_eq!(
                            prefix
                                .edges
                                .iter()
                                .map(|edge| edge.name.as_ref())
                                .collect::<Vec<_>>(),
                            expected
                        );
                    }
                }
                assert_eq!(
                    model(backward, forgets, wrong_initial, Some(report.work)),
                    Ok(report)
                );
            }
        }
    }
    let complete = model(true, true, true, None).unwrap();
    assert_eq!(
        model(true, true, true, Some(complete.work - 1)),
        Err(RefinementError::Model(ReplayError::Cutoff))
    );
}

#[test]
fn rejects_action_arguments_that_the_concrete_declaration_does_not_bind() {
    let mut map = mapping();
    map.actions[0] = RefinementAction::Named {
        action: 0,
        arguments: vec![RefinementArgument::ActionArgument(0)],
        allow_stutter: false,
    };
    let safe = Query::Invariant(bit(true));
    assert_eq!(
        check_refinement(
            RefinementModel {
                model: &concrete(false, false),
                constants: &[],
                invariant: &safe
            },
            RefinementModel {
                model: &abstraction(false),
                constants: &[],
                invariant: &safe
            },
            &map,
            &Meter::new(None),
        ),
        Err(RefinementError::InvalidMapping)
    );
}

#[test]
fn a_partial_abstract_safety_predicate_cannot_prove_transfer() {
    let safe = Query::Invariant(bit(true));
    let partial = Query::Invariant(Expr::Head(Box::new(Expr::Literal(
        Sort::Seq(Box::new(Sort::Bool), 1),
        Value::Seq(vec![]),
    ))));
    assert_eq!(
        check_refinement(
            RefinementModel {
                model: &concrete(false, false),
                constants: &[],
                invariant: &safe
            },
            RefinementModel {
                model: &abstraction(false),
                constants: &[],
                invariant: &partial
            },
            &mapping(),
            &Meter::new(None),
        ),
        Err(RefinementError::Model(ReplayError::Evaluation(
            Diagnostic::EmptyHead
        )))
    );
}
