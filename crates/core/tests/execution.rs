use model_workbench_core::*;
use std::collections::{BTreeSet, VecDeque};

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}
fn current(index: usize) -> Expr {
    Expr::Read(Read::Current(index))
}
fn next(index: usize) -> Expr {
    Expr::Read(Read::Next(index))
}
fn eq(a: Expr, b: Expr) -> Expr {
    Expr::Eq(Box::new(a), Box::new(b))
}
fn no(expr: Expr) -> Expr {
    Expr::Not(Box::new(expr))
}

fn model(variables: Vec<Sort>, init: Expr, relation: Expr, parameters: Vec<Sort>) -> Model {
    Model {
        constants: vec![],
        variables,
        facts: vec![],
        init,
        actions: vec![Action {
            name: "step".into(),
            parameters,
            step: Step::Relation(relation),
        }],
    }
}

fn compare(input: Model) -> (CheckedModel, Report) {
    let first_sort = input.variables.first().cloned();
    let auto = input.clone().check().unwrap();
    let mut generic = input.check().unwrap();
    generic.set_execution(ExecutionMode::Enumerate);
    let query = Query::Invariant(boolean(true));
    let actual = auto.run(&query, Some(5_000_000));
    let expected = generic.run(&query, Some(5_000_000));
    assert_eq!(actual.verdict, expected.verdict);
    assert_eq!(actual.states, expected.states);
    assert_eq!(actual.stats.named_edges, expected.stats.named_edges);
    if let Some(sort) = first_sort
        && let Some(initial) = actual.states.first().and_then(|s| s.first())
    {
        let goal = if sort == Sort::Bool {
            Value::Bool(true)
        } else {
            initial.clone()
        };
        let predicate = eq(current(0), Expr::Literal(sort, goal));
        for query in [
            Query::Reachable(predicate.clone()),
            Query::Invariant(predicate),
        ] {
            assert_eq!(
                auto.run(&query, Some(5_000_000)).verdict,
                generic.run(&query, Some(5_000_000)).verdict
            );
        }
    }
    for state in &actual.states {
        assert_eq!(
            auto.successors(state, None),
            generic.successors(state, None)
        );
    }
    (auto, actual)
}

fn generated_boolean(with_next: bool) -> proptest::strategy::BoxedStrategy<Expr> {
    use proptest::prelude::*;
    let mut atoms = vec![
        any::<bool>().prop_map(boolean).boxed(),
        (0usize..2).prop_map(current).boxed(),
        Just(Expr::Head(Box::new(Expr::Literal(
            Sort::Seq(Box::new(Sort::Bool), 1),
            Value::Seq(vec![]),
        ))))
        .boxed(),
    ];
    if with_next {
        atoms.push((0usize..2).prop_map(next).boxed());
    }
    proptest::strategy::Union::new(atoms)
        .prop_recursive(3, 24, 4, |inner| {
            prop_oneof![
                inner.clone().prop_map(no),
                (inner.clone(), inner.clone()).prop_map(|(a, b)| eq(a, b)),
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Expr::And),
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Expr::Or),
                (inner.clone(), inner.clone(), inner.clone()).prop_map(|(a, b, c)| Expr::If(
                    Box::new(a),
                    Box::new(b),
                    Box::new(c)
                )),
                (inner.clone(), inner).prop_map(|(a, b)| Expr::Call(
                    vec![a, b],
                    std::sync::Arc::new(Expr::And(vec![
                        Expr::Read(Read::Binding(1)),
                        Expr::Read(Read::Binding(0))
                    ]))
                )),
            ]
        })
        .boxed()
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(1024))]
    #[test]
    fn nested_total_and_partial_expressions_keep_verdicts_and_witnesses(
        initial in proptest::prelude::any::<(bool,bool)>(),
        a in generated_boolean(false), b in generated_boolean(false), guard in generated_boolean(true)
    ) {
        let init = Expr::And(vec![eq(current(0),boolean(initial.0)),eq(current(1),boolean(initial.1))]);
        let relation = Expr::And(vec![guard,eq(next(0),a),eq(next(1),b)]);
        compare(model(vec![Sort::Bool;2],init,relation,vec![]));
    }
}

fn expression(selector: usize) -> Expr {
    match selector {
        0 => boolean(false),
        1 => boolean(true),
        2 => current(0),
        3 => no(current(0)),
        4 => current(1),
        5 => no(current(1)),
        _ => unreachable!(),
    }
}
fn value(selector: usize, state: usize) -> bool {
    match selector {
        0 => false,
        1 => true,
        2 => state & 2 != 0,
        3 => state & 2 == 0,
        4 => state & 1 != 0,
        5 => state & 1 == 0,
        _ => unreachable!(),
    }
}
fn state_bits(state: &State) -> usize {
    state.iter().fold(0, |bits, v| {
        (bits << 1) | usize::from(*v == Value::Bool(true))
    })
}

#[test]
fn boolean_assignments_match_an_independent_truth_table_bfs() {
    // All 36 simultaneous assignments, 16 guards and four initial valuations.
    for a in 0..6 {
        for b in 0..6 {
            for guard in 0..16 {
                for initial in 0..4 {
                    let rows = (0..4)
                        .filter(|row| guard & (1 << row) != 0)
                        .map(|row| {
                            Expr::And(vec![
                                eq(current(0), boolean(row & 2 != 0)),
                                eq(current(1), boolean(row & 1 != 0)),
                            ])
                        })
                        .collect();
                    let relation = Expr::And(vec![
                        Expr::Or(rows),
                        eq(next(0), expression(a)),
                        eq(expression(b), next(1)),
                    ]);
                    let init = Expr::And(vec![
                        eq(current(0), boolean(initial & 2 != 0)),
                        eq(current(1), boolean(initial & 1 != 0)),
                    ]);
                    let (checked, actual) =
                        compare(model(vec![Sort::Bool; 2], init, relation, vec![]));
                    assert!(checked.execution_info().direct_initialization);
                    assert_eq!(checked.execution_info().direct_actions, 1);
                    let mut visited = BTreeSet::from([initial]);
                    let mut queue = VecDeque::from([initial]);
                    let mut ordered = vec![initial];
                    let mut edges = 0;
                    while let Some(source) = queue.pop_front() {
                        if guard & (1 << source) != 0 {
                            edges += 1;
                            let target = (usize::from(value(a, source)) << 1)
                                | usize::from(value(b, source));
                            if visited.insert(target) {
                                ordered.push(target);
                                queue.push_back(target);
                            }
                        }
                    }
                    assert_eq!(
                        actual.states.iter().map(state_bits).collect::<Vec<_>>(),
                        ordered
                    );
                    assert_eq!(actual.stats.named_edges, edges);
                }
            }
        }
    }
}

#[test]
fn quantified_map_initializers_are_complete_including_empty_domains() {
    for size in 0..=3 {
        let keys = Sort::Atom {
            name: "Client".into(),
            size,
        };
        let map = Sort::Map(Box::new(keys.clone()), Box::new(Sort::Bool));
        let binding = Expr::Read(Read::Binding(0));
        let init = Expr::All(
            keys.clone(),
            Box::new(eq(
                Expr::Get(Box::new(current(0)), Box::new(binding.clone())),
                boolean(false),
            )),
        );
        let relation = eq(
            next(0),
            Expr::Put(
                Box::new(current(0)),
                Box::new(binding),
                Box::new(boolean(true)),
            ),
        );
        let (checked, report) = compare(model(vec![map], init, relation, vec![keys]));
        assert_eq!(report.verdict, Verdict::Holds);
        assert!(checked.execution_info().direct_initialization);
        assert_eq!(checked.execution_info().direct_actions, 1);
        assert_eq!(report.states.len(), 1 << size);
    }
}

#[test]
fn incomplete_conflicting_and_cross_state_definitions_keep_enumeration() {
    for relation in [
        eq(next(0), boolean(false)),
        Expr::And(vec![
            eq(next(0), boolean(false)),
            eq(next(0), boolean(true)),
            eq(next(1), boolean(false)),
        ]),
        Expr::And(vec![eq(next(0), next(1)), eq(next(1), boolean(false))]),
        Expr::Or(vec![
            eq(next(0), boolean(false)),
            eq(next(1), boolean(true)),
        ]),
    ] {
        let init = Expr::And(vec![
            eq(current(0), current(1)),
            eq(current(1), boolean(false)),
        ]);
        let (checked, _) = compare(model(vec![Sort::Bool; 2], init, relation, vec![]));
        assert!(!checked.execution_info().direct_initialization);
        assert_eq!(checked.execution_info().direct_actions, 0);
    }
}

#[test]
fn discarded_targets_must_not_hide_partial_or_eager_helper_errors() {
    let empty = Expr::Literal(Sort::Seq(Box::new(Sort::Bool), 1), Value::Seq(vec![]));
    for partial in [
        Expr::Head(Box::new(empty.clone())),
        Expr::Call(
            vec![Expr::Head(Box::new(empty))],
            std::sync::Arc::new(boolean(true)),
        ),
    ] {
        let relation = Expr::And(vec![
            Expr::If(
                Box::new(next(0)),
                Box::new(partial),
                Box::new(boolean(true)),
            ),
            eq(next(0), boolean(false)),
        ]);
        let (checked, report) = compare(model(
            vec![Sort::Bool],
            eq(current(0), boolean(false)),
            relation,
            vec![],
        ));
        assert_eq!(checked.execution_info().direct_actions, 0);
        assert_eq!(
            report.verdict,
            Verdict::EvaluationError(Diagnostic::EmptyHead)
        );
    }
}

#[test]
fn plan_analysis_is_bounded_and_cutoff_is_not_an_evaluation_error() {
    let mut conjuncts = vec![eq(next(0), boolean(false))];
    conjuncts.extend((0..22_000).map(|_| boolean(true)));
    let (checked, report) = compare(model(
        vec![Sort::Bool],
        eq(current(0), boolean(false)),
        Expr::And(conjuncts),
        vec![],
    ));
    assert_eq!(checked.execution_info().direct_actions, 0);
    assert_eq!(report.verdict, Verdict::Holds);
    assert_eq!(
        checked
            .run(&Query::Invariant(boolean(true)), Some(1))
            .verdict,
        Verdict::Cutoff
    );
}

#[test]
fn oversized_intermediate_records_are_not_certified_total() {
    let wide = Sort::Record(vec![Sort::Bool; 2_048]);
    let value = Value::Record(vec![Value::Bool(false); 2_048]);
    let record = Expr::Record(vec![Expr::Read(Read::Constant(0)); 2]);
    let partial = eq(record.clone(), record);
    let relation = Expr::And(vec![
        Expr::If(
            Box::new(next(0)),
            Box::new(partial),
            Box::new(boolean(true)),
        ),
        eq(next(0), boolean(false)),
    ]);
    let mut input = model(
        vec![Sort::Bool],
        eq(current(0), boolean(false)),
        relation,
        vec![],
    );
    input.constants.push((wide, value));
    let (checked, report) = compare(input);
    assert_eq!(checked.execution_info().direct_actions, 0);
    assert_eq!(
        report.verdict,
        Verdict::EvaluationError(Diagnostic::Domain(DomainError::MaterializationLimit))
    );
}

#[test]
fn seed_residual_false_and_empty_state_product_keep_their_verdicts() {
    let (checked, report) = compare(model(vec![], boolean(true), boolean(true), vec![]));
    assert_eq!(report.states, vec![State::new()]);
    assert!(checked.execution_info().direct_initialization);
    let (_, report) = compare(model(
        vec![Sort::Bool],
        Expr::And(vec![eq(current(0), boolean(false)), boolean(false)]),
        eq(next(0), boolean(true)),
        vec![],
    ));
    assert_eq!(report.verdict, Verdict::NoInitialState);
    let empty = Sort::Atom {
        name: "Empty".into(),
        size: 0,
    };
    let (_, report) = compare(model(vec![empty], boolean(true), boolean(true), vec![]));
    assert_eq!(report.verdict, Verdict::NoInitialState);
}

#[test]
fn oversized_intermediate_inside_a_map_value_prevents_direct_initialization() {
    let wide = Sort::Record(vec![Sort::Bool; 2_048]);
    let value = Value::Record(vec![Value::Bool(false); 2_048]);
    let record = Expr::Record(vec![Expr::Read(Read::Constant(0)); 2]);
    let map = |value| {
        Expr::MakeMap(
            Sort::Bool,
            Sort::Bool,
            vec![(boolean(false), value), (boolean(true), boolean(true))],
        )
    };
    let mut input = model(
        vec![
            Sort::Bool,
            Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Bool)),
        ],
        Expr::And(vec![
            Expr::If(
                Box::new(current(0)),
                Box::new(eq(current(1), map(eq(record.clone(), record)))),
                Box::new(boolean(true)),
            ),
            no(current(0)),
            eq(current(1), map(boolean(false))),
        ]),
        boolean(false),
        vec![],
    );
    input.constants.push((wide, value));
    let (checked, report) = compare(input);
    assert_eq!(
        checked.execution_info().initialization_fallback,
        Some(InitializationFallback::UnprovenTotality)
    );
    assert_eq!(
        report.verdict,
        Verdict::EvaluationError(Diagnostic::Domain(DomainError::MaterializationLimit))
    );
}

#[cfg(all(
    feature = "behavioral-reduction-study",
    not(feature = "branch-observation-study")
))]
#[path = "execution/read_audit.rs"]
mod read_audit;

#[cfg(all(
    feature = "behavioral-reduction-study",
    feature = "branch-observation-study"
))]
#[test]
fn read_audit_declines_observation_builds_before_typing() {
    let checked = model(vec![Sort::Bool], boolean(true), boolean(true), vec![])
        .check()
        .unwrap();
    let mut property = current(0);
    for _ in 0..64 {
        property = Expr::ObserveCondition(0, Box::new(property));
    }
    let query = Query::Invariant(property);
    assert_eq!(checked.audit_safety_reads(&query, 0), Ok((None, 0)));
    let template = Template {
        constants: Vec::new(),
        variables: vec![Sort::Bool],
        facts: Vec::new(),
        init: boolean(true),
        actions: Vec::new(),
    }
    .check()
    .unwrap();
    let attempt = template.study_fixed_safety_projection(&query, 0);
    assert_eq!(attempt.outcome, ProjectionOutcome::Unsupported);
    assert_eq!(attempt.stats.work, 0);
    assert!(matches!(
        checked.study_prefix_successors(&vec![Value::Bool(false)], 0),
        Ok(None)
    ));
}

#[cfg(all(
    feature = "behavioral-reduction-study",
    not(feature = "branch-observation-study")
))]
#[path = "execution/projected_safety.rs"]
mod projected_safety;

#[cfg(all(
    feature = "behavioral-reduction-study",
    not(feature = "branch-observation-study")
))]
#[path = "execution/binding_prefix.rs"]
mod binding_prefix;

#[cfg(all(
    feature = "behavioral-reduction-study",
    not(feature = "branch-observation-study")
))]
#[path = "execution/binding_membership.rs"]
mod binding_membership;
