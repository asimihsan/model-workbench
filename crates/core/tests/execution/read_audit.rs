use super::*;

fn model(count: usize, rows: Vec<(Expr, usize, Expr)>) -> CheckedModel {
    Model {
        constants: vec![],
        variables: vec![Sort::Bool; count],
        facts: vec![],
        init: boolean(true),
        actions: rows
            .into_iter()
            .enumerate()
            .map(|(index, (guard, slot, rhs))| Action {
                name: format!("step{index}").into(),
                parameters: vec![],
                step: Step::Update {
                    guard,
                    writes: vec![(slot, rhs)],
                },
            })
            .collect(),
    }
    .check()
    .unwrap()
}

#[test]
fn audit_closes_backwards_through_guards_writes_and_eager_arguments() {
    let checked = model(
        6,
        vec![
            (current(4), 2, boolean(true)),
            (boolean(true), 1, current(2)),
            (
                current(3),
                0,
                Expr::Call(vec![current(1)], std::sync::Arc::new(boolean(true))),
            ),
        ],
    );
    let query = Query::Invariant(current(0));
    let (audit, work) = checked.audit_safety_reads(&query, 1000).unwrap();
    let audit = audit.unwrap();
    assert_eq!(audit.property_slots, BTreeSet::from([0]));
    assert_eq!(audit.transition_closure, BTreeSet::from([0, 1, 2, 3, 4]));
    assert_eq!(
        checked.audit_safety_reads(&query, work - 1),
        Err(Diagnostic::WorkLimit)
    );
    for allowance in [work, work + 1] {
        assert_eq!(
            checked.audit_safety_reads(&query, allowance),
            Ok((Some(audit.clone()), work))
        );
    }
    assert_eq!(
        checked.audit_safety_reads(&Query::Reachable(current(0)), 0),
        Ok((None, 0))
    );
}

proptest::proptest! {
    #[test]
    fn audit_matches_independent_dependency_paths(
        rows in proptest::collection::vec((0usize..4, 0usize..4, 0usize..4), 0..7),
        observed in 0usize..4,
    ) {
        let model = model(4, rows.iter().map(|&(write, guard, rhs)| {
            (current(guard), write, current(rhs))
        }).collect());
        let (actual, _) = model.audit_safety_reads(&Query::Invariant(current(observed)), 1000).unwrap();
        // Boolean adjacency power via Floyd–Warshall. The oracle does not
        // use the audit's retained-slot work queue or typed expression walk.
        let mut paths = [[false; 4]; 4];
        for (slot, row) in paths.iter_mut().enumerate() {
            row[slot] = true;
        }
        for (write, guard, rhs) in rows {
            paths[write][guard] = true;
            paths[write][rhs] = true;
        }
        for intermediate in 0..4 {
            let onward = paths[intermediate];
            for source in &mut paths {
                if source[intermediate] {
                    for (reachable, through_intermediate) in source.iter_mut().zip(onward) {
                        *reachable |= through_intermediate;
                    }
                }
            }
        }
        let expected: BTreeSet<_> = paths[observed].iter().enumerate()
            .filter_map(|(slot, reachable)| reachable.then_some(slot)).collect();
        proptest::prop_assert_eq!(actual.unwrap().transition_closure, expected);
    }
}

#[test]
fn simultaneous_writes_keep_each_rhs_separate() {
    let mut source = Model {
        constants: vec![],
        variables: vec![Sort::Bool; 5],
        facts: vec![],
        init: boolean(true),
        actions: vec![Action {
            name: "step".into(),
            parameters: vec![],
            step: Step::Update {
                guard: current(4),
                writes: vec![(0, current(2)), (1, current(3))],
            },
        }],
    };
    let checked = source.clone().check().unwrap();
    let query = Query::Invariant(current(0));
    let (audit, _) = checked.audit_safety_reads(&query, 1000).unwrap();
    assert_eq!(audit.unwrap().transition_closure, BTreeSet::from([0, 2, 4]));
    assert_eq!(
        checked.audit_safety_reads(&Query::Invariant(next(0)), 1000),
        Err(Diagnostic::InvalidRead)
    );

    source.actions[0].step = Step::Relation(boolean(true));
    let (audit, _) = source
        .check()
        .unwrap()
        .audit_safety_reads(&query, 1000)
        .unwrap();
    assert!(audit.is_none());
}

fn empty_head() -> Expr {
    Expr::Head(Box::new(Expr::Literal(
        Sort::Seq(Box::new(Sort::Bool), 1),
        Value::Seq(vec![]),
    )))
}

fn fixed_model(fixed: bool, rows: Vec<(Expr, usize, Expr)>) -> CheckedModel {
    Model {
        constants: vec![(Sort::Bool, Value::Bool(fixed))],
        variables: vec![Sort::Bool; 3],
        facts: vec![],
        init: boolean(true),
        actions: rows
            .into_iter()
            .enumerate()
            .map(|(index, (guard, slot, rhs))| Action {
                name: format!("step{index}").into(),
                parameters: vec![],
                step: Step::Update {
                    guard,
                    writes: vec![(slot, rhs)],
                },
            })
            .collect(),
    }
    .check()
    .unwrap()
}

#[test]
fn fixed_guard_specialization_preserves_prefix_errors_and_eager_arguments() {
    let policy = Expr::Read(Read::Constant(0));
    let enabled = Expr::And(vec![current(1), policy.clone(), current(2)]);
    let prefix_error = Expr::And(vec![
        Expr::Call(vec![empty_head()], std::sync::Arc::new(boolean(true))),
        policy.clone(),
    ]);
    let disabled = Expr::And(vec![current(1), policy, empty_head()]);
    let rows = vec![
        (enabled, 0, boolean(false)),
        (disabled, 0, empty_head()),
        (prefix_error, 0, boolean(false)),
    ];
    let query = Query::Invariant(current(0));
    let repaired = fixed_model(false, rows.clone());
    let active = fixed_model(true, rows);
    let (audit, work) = repaired.audit_safety_reads(&query, 1_000).unwrap();
    let audit = audit.unwrap();
    assert_eq!(audit.fixed_disabled_actions, [0, 1]);
    assert_eq!(audit.transition_closure, BTreeSet::from([0]));
    assert!(matches!(
        repaired.successors(&vec![Value::Bool(true); 3], None),
        Err(Verdict::EvaluationError(Diagnostic::EmptyHead))
    ));
    assert_eq!(
        repaired.audit_safety_reads(&query, work - 1),
        Err(Diagnostic::WorkLimit)
    );
    assert_eq!(
        repaired.audit_safety_reads(&query, work),
        Ok((Some(audit), work))
    );
    let (other, _) = active.audit_safety_reads(&query, 1_000).unwrap();
    let other = other.unwrap();
    assert!(other.fixed_disabled_actions.is_empty());
    assert_eq!(other.transition_closure, BTreeSet::from([0, 1, 2]));
}

#[derive(Clone, Copy, Debug)]
enum Term {
    False,
    True,
    State,
    Fixed,
    Partial,
}

fn term(index: usize) -> Term {
    [
        Term::False,
        Term::True,
        Term::State,
        Term::Fixed,
        Term::Partial,
    ][index]
}

impl Term {
    fn expression(self) -> Expr {
        match self {
            Self::False => boolean(false),
            Self::True => boolean(true),
            Self::State => current(1),
            Self::Fixed => Expr::Read(Read::Constant(0)),
            Self::Partial => empty_head(),
        }
    }

    fn evaluate(self, state: bool, policy: bool) -> Option<bool> {
        match self {
            Self::False => Some(false),
            Self::True => Some(true),
            Self::State => Some(state),
            Self::Fixed => Some(policy),
            Self::Partial => None,
        }
    }
}

proptest::proptest! {
    #[test]
    fn fixed_disabled_guards_are_total_and_false_on_all_boolean_inputs(
        indices in proptest::collection::vec(0usize..5, 0..6),
        policy in proptest::prelude::any::<bool>(),
        disjunction in proptest::prelude::any::<bool>(),
        negate in proptest::prelude::any::<bool>(),
    ) {
        let terms: Vec<_> = indices.into_iter().map(term).collect();
        let expressions = terms.iter().map(|term| term.expression()).collect();
        let mut guard = if disjunction { Expr::Or(expressions) } else { Expr::And(expressions) };
        if negate {
            guard = no(guard);
        }
        let checked = fixed_model(policy, vec![(guard, 0, boolean(false))]);
        let (audit, _) = checked.audit_safety_reads(&Query::Invariant(current(0)), 1000).unwrap();
        if audit.unwrap().fixed_disabled_actions == [0] {
            for state in [false, true] {
                let mut expected = Some(!disjunction);
                for term in &terms {
                    expected = term.evaluate(state, policy);
                    if expected != Some(!disjunction) {
                        break;
                    }
                }
                proptest::prop_assert_eq!(expected.map(|value| value ^ negate), Some(false), "state={:?}", state);
            }
        }
    }
}

#[test]
fn fixed_conditional_only_skips_errors_when_no_evaluated_branch_fails() {
    let conditional =
        |condition, yes, no| Expr::If(Box::new(condition), Box::new(yes), Box::new(no));
    let checked = fixed_model(
        false,
        vec![
            (
                conditional(Expr::Read(Read::Constant(0)), empty_head(), boolean(false)),
                0,
                boolean(false),
            ),
            (
                conditional(current(1), boolean(false), boolean(false)),
                0,
                boolean(false),
            ),
            (
                conditional(current(2), empty_head(), boolean(false)),
                0,
                boolean(false),
            ),
            (
                conditional(empty_head(), boolean(false), boolean(false)),
                0,
                boolean(false),
            ),
        ],
    );
    let (audit, _) = checked
        .audit_safety_reads(&Query::Invariant(current(0)), 1000)
        .unwrap();
    let audit = audit.unwrap();
    assert_eq!(audit.fixed_disabled_actions, [0, 1]);
    assert_eq!(audit.transition_closure, BTreeSet::from([0, 2]));
}

#[test]
fn grounded_total_helper_prefix_has_no_error_before_false_policy() {
    let argument = Expr::Read(Read::Binding(0));
    let nested = Expr::Call(
        vec![argument.clone()],
        std::sync::Arc::new(eq(argument.clone(), current(1))),
    );
    let helper = Expr::Call(vec![argument], std::sync::Arc::new(nested));
    let checked = Model {
        constants: vec![(Sort::Bool, Value::Bool(false))],
        variables: vec![Sort::Bool; 2],
        facts: vec![],
        init: boolean(true),
        actions: vec![Action {
            name: "guarded".into(),
            parameters: vec![Sort::Bool],
            step: Step::Update {
                guard: Expr::And(vec![helper, Expr::Read(Read::Constant(0))]),
                writes: vec![(0, empty_head())],
            },
        }],
    }
    .check()
    .unwrap();
    let (audit, _) = checked
        .audit_safety_reads(&Query::Invariant(current(0)), 1000)
        .unwrap();
    assert_eq!(audit.unwrap().fixed_disabled_actions, [0]);
    for flag in [false, true] {
        assert!(
            checked
                .successors(&vec![Value::Bool(false), Value::Bool(flag)], None)
                .unwrap()
                .named
                .is_empty()
        );
    }
}

#[test]
fn potentially_failing_hidden_write_keeps_its_inputs_and_enabling_reads() {
    let sequence = Sort::Seq(Box::new(Sort::Bool), 1);
    let hidden_write = Expr::Head(Box::new(current(1)));
    let model = |enabled| {
        Model {
            constants: vec![(Sort::Bool, Value::Bool(enabled))],
            variables: vec![
                Sort::Bool,
                sequence.clone(),
                Sort::Bool,
                Sort::Bool,
                Sort::Bool,
            ],
            facts: vec![],
            init: boolean(true),
            actions: vec![
                Action {
                    name: "hidden".into(),
                    parameters: vec![],
                    step: Step::Update {
                        guard: Expr::And(vec![Expr::Read(Read::Constant(0)), current(2)]),
                        writes: vec![(4, hidden_write.clone())],
                    },
                },
                Action {
                    name: "refresh".into(),
                    parameters: vec![],
                    step: Step::Update {
                        guard: boolean(true),
                        writes: vec![(
                            1,
                            Expr::If(
                                Box::new(current(3)),
                                Box::new(Expr::Literal(sequence.clone(), Value::Seq(vec![]))),
                                Box::new(Expr::Literal(
                                    sequence.clone(),
                                    Value::Seq(vec![Value::Bool(true)]),
                                )),
                            ),
                        )],
                    },
                },
            ],
        }
        .check()
        .unwrap()
    };
    let state = |queue, enabled| {
        vec![
            Value::Bool(true),
            Value::Seq(queue),
            Value::Bool(enabled),
            Value::Bool(false),
            Value::Bool(false),
        ]
    };
    let enabled = model(true);
    let query = Query::Invariant(current(0));
    let (audit, _) = enabled.audit_safety_reads(&query, 1000).unwrap();
    let audit = audit.unwrap();
    assert_eq!(audit.possible_diagnostic_slots, BTreeSet::from([1, 2]));
    assert_eq!(audit.transition_closure, BTreeSet::from([0, 1, 2, 3]));
    assert!(matches!(
        enabled.successors(&state(vec![], true), None),
        Err(Verdict::EvaluationError(Diagnostic::EmptyHead))
    ));
    assert!(enabled.successors(&state(vec![], false), None).is_ok());
    assert!(
        enabled
            .successors(&state(vec![Value::Bool(true)], true), None)
            .is_ok()
    );

    let disabled = model(false);
    let (audit, _) = disabled.audit_safety_reads(&query, 1000).unwrap();
    let audit = audit.unwrap();
    assert!(audit.possible_diagnostic_slots.is_empty());
    assert_eq!(audit.transition_closure, BTreeSet::from([0]));
}

#[test]
fn potentially_failing_hidden_guard_keeps_its_inputs_even_with_total_writes() {
    let checked = fixed_model(
        true,
        vec![(Expr::And(vec![current(1), empty_head()]), 2, boolean(false))],
    );
    let (audit, _) = checked
        .audit_safety_reads(&Query::Invariant(current(0)), 1000)
        .unwrap();
    let audit = audit.unwrap();
    assert_eq!(audit.possible_diagnostic_slots, BTreeSet::from([1]));
    assert_eq!(audit.transition_closure, BTreeSet::from([0, 1]));
    let source = |guard_input| {
        vec![
            Value::Bool(true),
            Value::Bool(guard_input),
            Value::Bool(true),
        ]
    };
    assert!(
        checked
            .successors(&source(false), None)
            .unwrap()
            .named
            .is_empty()
    );
    assert!(matches!(
        checked.successors(&source(true), None),
        Err(Verdict::EvaluationError(Diagnostic::EmptyHead))
    ));
}
