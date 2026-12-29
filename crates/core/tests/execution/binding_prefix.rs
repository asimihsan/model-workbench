use super::*;

fn parameter(slot: usize) -> Expr {
    Expr::Read(Read::Binding(slot))
}

fn action(name: &str, arity: usize, guard: Expr, value: Expr) -> Action {
    Action {
        name: name.into(),
        parameters: vec![Sort::Bool; arity],
        step: Step::Update {
            guard,
            writes: vec![(0, value)],
        },
    }
}

fn checked(actions: Vec<Action>) -> CheckedModel {
    Model {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: boolean(true),
        actions,
    }
    .check()
    .unwrap()
}

#[test]
fn binding_prefix_visits_every_enabled_ground_call_in_order() {
    let helper = Expr::Call(
        vec![parameter(0)],
        std::sync::Arc::new(Expr::All(
            Sort::Bool,
            Box::new(eq(parameter(1), parameter(1))),
        )),
    );
    let model = checked(vec![action(
        "copies",
        3,
        Expr::And(vec![helper, parameter(0)]),
        current(0),
    )]);
    let state = vec![Value::Bool(false)];
    let report = model
        .study_prefix_successors(&state, 1000)
        .unwrap()
        .unwrap();
    assert_eq!(report.successors, model.successors(&state, None).unwrap());
    assert_eq!(report.successors.named.len(), 4);
    assert_eq!(report.candidates_visited, 5);
    assert_eq!(report.prefix_rejections, 1);
    assert!(matches!(
        model.study_prefix_successors(&state, report.work - 1),
        Err(Verdict::Cutoff)
    ));
    for budget in [report.work, report.work + 1] {
        let repeated = model
            .study_prefix_successors(&state, budget)
            .unwrap()
            .unwrap();
        assert_eq!(repeated.successors, report.successors);
        assert_eq!(repeated.work, report.work);
    }
}

#[test]
fn binding_prefix_does_not_skip_an_error_in_an_eager_suffix_argument() {
    let empty_head = Expr::Head(Box::new(Expr::Literal(
        Sort::Seq(Box::new(Sort::Bool), 1),
        Value::Seq(vec![]),
    )));
    let eager = Expr::If(
        Box::new(parameter(2)),
        Box::new(empty_head),
        Box::new(boolean(true)),
    );
    let model = checked(vec![action(
        "partial",
        3,
        Expr::And(vec![
            Expr::Call(vec![eager], std::sync::Arc::new(boolean(true))),
            boolean(false),
        ]),
        current(0),
    )]);
    let state = vec![Value::Bool(false)];
    let ordinary = model.successors(&state, None).unwrap_err();
    assert_eq!(ordinary, Verdict::EvaluationError(Diagnostic::EmptyHead));
    assert_eq!(
        model.study_prefix_successors(&state, 1000).unwrap_err(),
        ordinary
    );
}

#[test]
fn binding_prefix_preserves_empty_and_zero_arity_products() {
    let mut impossible = action("impossible", 1, Expr::And(vec![boolean(true)]), current(0));
    impossible.parameters = vec![Sort::Atom {
        name: "Nobody".into(),
        size: 0,
    }];
    let model = checked(vec![
        impossible,
        action("always", 0, Expr::And(vec![boolean(true)]), current(0)),
    ]);
    let state = vec![Value::Bool(false)];
    let expected = model.successors(&state, None).unwrap();
    let report = model
        .study_prefix_successors(&state, 1000)
        .unwrap()
        .unwrap();
    assert_eq!(report.successors, expected);
    assert_eq!(report.candidates_visited, 1);
    assert_eq!(report.successors.named[0].name.as_ref(), "always");
}

fn leaf(index: usize) -> Expr {
    match index {
        0 => boolean(false),
        1 => boolean(true),
        2 => current(0),
        3 => parameter(0),
        4 => parameter(1),
        _ => no(parameter(2)),
    }
}

proptest::proptest! {
    #[test]
    fn binding_prefix_agrees_with_full_cartesian_visitation(
        guard in proptest::collection::vec(0usize..6, 0..5),
        write in 0usize..6,
        initial in proptest::prelude::any::<bool>(),
    ) {
        let model = checked(vec![action(
            "step",
            3,
            Expr::And(guard.into_iter().map(leaf).collect()),
            leaf(write),
        )]);
        let state = vec![Value::Bool(initial)];
        let ordinary = model.successors(&state, None).unwrap();
        let study = model.study_prefix_successors(&state, 1000).unwrap().unwrap();
        proptest::prop_assert_eq!(study.successors, ordinary);
        proptest::prop_assert!(study.candidates_visited <= 8);
    }
}
