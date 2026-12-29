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

#[test]
fn prefix_safety_stops_before_a_later_ground_call_and_replays_within_budget() {
    let partial = Expr::Head(Box::new(Expr::Literal(
        Sort::Seq(Box::new(Sort::Bool), 1),
        Value::Seq(vec![]),
    )));
    let actions = vec![action(
        "attempt",
        3,
        Expr::And(vec![
            Expr::And(vec![Expr::And(vec![]), parameter(0)]),
            Expr::And(vec![Expr::If(
                Box::new(parameter(2)),
                Box::new(partial),
                Box::new(boolean(true)),
            )]),
        ]),
        boolean(true),
    )];
    let model = Model {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: no(current(0)),
        actions: actions.clone(),
    }
    .check()
    .unwrap();
    let template = Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: no(current(0)),
        actions,
    }
    .check()
    .unwrap();
    let query = Query::Invariant(no(current(0)));
    let full = model.run(&query, None);
    let report = model.study_prefix_safety(&query, 1000).unwrap().unwrap();
    assert_eq!(report.report.verdict, full.verdict);
    assert!(matches!(report.report.verdict, Verdict::Violation(_)));
    assert_eq!(report.report.states, full.states);
    assert_eq!(report.report.stats.named_edges, 1);
    assert_eq!(report.candidates_visited, 2);
    assert_eq!(report.prefix_rejections, 1);
    assert!(report.analysis_work > 0);
    assert!(report.replay_work > 0);
    for limit in [
        report.report.stats.work - 1,
        report.report.stats.work,
        report.report.stats.work + 1,
    ] {
        let result = model.study_prefix_safety(&query, limit).unwrap().unwrap();
        if limit < report.report.stats.work {
            assert_eq!(result.report.verdict, Verdict::Cutoff);
        } else {
            assert_eq!(result.report.verdict, full.verdict);
            assert_eq!(result.report.stats.work, report.report.stats.work);
        }
    }

    let exhaustive = Query::Invariant(boolean(true));
    let ordinary = model.run(&exhaustive, None);
    assert_eq!(
        ordinary.verdict,
        Verdict::EvaluationError(Diagnostic::EmptyHead)
    );
    let prefix = model
        .study_prefix_safety(&exhaustive, 1000)
        .unwrap()
        .unwrap();
    assert_eq!(prefix.report.verdict, ordinary.verdict);
    assert_eq!(prefix.report.states, ordinary.states);
    assert_eq!(prefix.report.stats.named_edges, ordinary.stats.named_edges);
    assert_eq!(prefix.candidates_visited, 3);
    assert_eq!(prefix.prefix_rejections, 1);
    assert_eq!(prefix.replay_work, 0);

    let combined = template.study_fixed_safety_projected_prefix(&query, 1000);
    assert_eq!(combined.outcome, ProjectionOutcome::Checked(full.verdict));
    assert!(combined.replay_work > 0);
    let combined = template.study_fixed_safety_projected_prefix(&exhaustive, 1000);
    assert_eq!(
        combined.outcome,
        ProjectionOutcome::Checked(ordinary.verdict)
    );
    assert_eq!(combined.stats.named_edges, ordinary.stats.named_edges);
    assert_eq!(combined.replay_work, 0);
}

proptest::proptest! {
    #[test]
    fn prefix_safety_preserves_breadth_first_results(
        actions in proptest::collection::vec(
            (proptest::collection::vec(0usize..6, 0..5), 0usize..6), 0..5
        ),
        initial in proptest::prelude::any::<bool>(),
        predicate in 0usize..4,
    ) {
        let model = Model {
            constants: vec![],
            variables: vec![Sort::Bool],
            facts: vec![],
            init: eq(current(0), boolean(initial)),
            actions: actions.into_iter().enumerate().map(|(id, (guard, write))| {
                action(
                    &format!("action{id}"), 3,
                    Expr::And(guard.into_iter().map(leaf).collect()),
                    leaf(write),
                )
            }).collect(),
        }.check().unwrap();
        let property = if predicate == 3 { no(current(0)) } else { leaf(predicate) };
        let query = Query::Invariant(property);
        let ordinary = model.run(&query, None);
        let study = model.study_prefix_safety(&query, 4000).unwrap().unwrap().report;
        proptest::prop_assert_eq!(study.verdict, ordinary.verdict);
        proptest::prop_assert_eq!(study.states, ordinary.states);
        proptest::prop_assert_eq!(study.stats.named_edges, ordinary.stats.named_edges);
    }
}
