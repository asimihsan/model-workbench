use super::*;

fn template(initial: Expr, facts: Vec<Expr>, actions: Vec<Action>) -> CheckedTemplate {
    Template {
        constants: vec![],
        variables: vec![Sort::Bool; 2],
        facts,
        init: initial,
        actions,
    }
    .check()
    .unwrap()
}

fn step(name: &str, guard: Expr, slot: usize, rhs: Expr) -> Action {
    Action {
        name: name.into(),
        parameters: vec![],
        step: Step::Update {
            guard,
            writes: vec![(slot, rhs)],
        },
    }
}

#[test]
fn read_audit_projection_distinguishes_empty_key_empty_seed_and_false_fact() {
    let query = Query::Invariant(boolean(true));
    for (facts, seed, expected, states, edges) in [
        (vec![], true, Verdict::Holds, 1, 1),
        (vec![], false, Verdict::NoInitialState, 0, 0),
        (vec![boolean(false)], true, Verdict::NoInstance, 0, 0),
    ] {
        let model = template(
            boolean(seed),
            facts,
            vec![step("flip", boolean(true), 1, no(current(1)))],
        );
        let report = model.study_fixed_safety_projection(&query, 10_000);
        assert_eq!(report.outcome, ProjectionOutcome::Checked(expected));
        assert_eq!(
            (report.stats.states, report.stats.named_edges),
            (states, edges)
        );
        assert_eq!(report.cutoff, None);
    }
}

#[test]
fn read_audit_projection_replays_concrete_failure_inside_the_budget() {
    let model = template(
        Expr::And(vec![no(current(0)), no(current(1))]),
        vec![],
        vec![
            step("flip_hidden", boolean(true), 1, no(current(1))),
            step("violate", boolean(true), 0, boolean(true)),
        ],
    );
    let query = Query::Invariant(no(current(0)));
    let report = model.study_fixed_safety_projection(&query, 10_000);
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &report.outcome else {
        panic!("{report:?}");
    };
    assert_eq!(witness.edges.len(), 1);
    assert_eq!(witness.edges[0].name.as_ref(), "violate");
    assert!(report.replay_work > 0);
    let exact = model.study_fixed_safety_projection(&query, report.stats.work);
    assert_eq!(exact.outcome, report.outcome);
    let above = model.study_fixed_safety_projection(&query, report.stats.work + 1);
    assert_eq!(above.outcome, report.outcome);
    assert_eq!(above.stats.work, report.stats.work);
    let below = model.study_fixed_safety_projection(&query, report.stats.work - 1);
    assert_eq!(below.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
    assert_eq!(below.cutoff, Some(ProjectionCutoff::Replay));
}

#[test]
fn read_audit_projection_preserves_error_from_an_invisible_action() {
    let model = template(
        Expr::And(vec![no(current(0)), no(current(1))]),
        vec![],
        vec![
            step("enable", boolean(true), 1, boolean(true)),
            step(
                "partial",
                current(1),
                0,
                Expr::Head(Box::new(Expr::Literal(
                    Sort::Seq(Box::new(Sort::Bool), 1),
                    Value::Seq(vec![]),
                ))),
            ),
        ],
    );
    let query = Query::Invariant(boolean(true));
    let report = model.study_fixed_safety_projection(&query, 10_000);
    let ordinary = model.run(&query, &Meter::new(Some(10_000)));
    assert_eq!(
        ordinary.verdict,
        Verdict::EvaluationError(Diagnostic::EmptyHead)
    );
    assert_eq!(report.outcome, ProjectionOutcome::Checked(ordinary.verdict));
}

#[test]
fn read_audit_delta_cache_preserves_named_edges_targets_and_every_cutoff() {
    let queue = Sort::Seq(Box::new(Sort::Bool), 2);
    let empty = Expr::Literal(queue.clone(), Value::Seq(vec![]));
    let full = Expr::Literal(queue.clone(), Value::Seq(vec![Value::Bool(true); 2]));
    let two_queues = Expr::Or(vec![eq(current(1), empty), eq(current(1), full.clone())]);
    let query = Query::Invariant(Expr::And(vec![
        Expr::Or(vec![current(0), no(current(0))]),
        two_queues.clone(),
        no(current(2)),
    ]));
    for (failure, middle_only) in [(false, false), (false, true), (true, false), (true, true)] {
        let binding = Sort::Atom {
            name: "Choice".into(),
            size: 3,
        };
        let middle = Value::Atom("Choice".into(), 1);
        let mut guard = no(current(0));
        if middle_only {
            guard = Expr::And(vec![
                guard,
                eq(
                    Expr::Read(Read::Binding(0)),
                    Expr::Literal(binding.clone(), middle.clone()),
                ),
            ]);
        }
        let mut activate = step("activate", guard, 0, boolean(true));
        activate
            .parameters
            .push(if middle_only { binding } else { Sort::Bool });
        let mut actions = vec![activate];
        if failure {
            actions.push(step(
                "fail",
                Expr::And(vec![current(0), eq(current(1), full.clone())]),
                2,
                boolean(true),
            ));
        }
        let model = Template {
            constants: vec![],
            variables: vec![Sort::Bool, queue.clone(), Sort::Bool],
            facts: vec![],
            init: Expr::And(vec![no(current(0)), two_queues.clone(), no(current(2))]),
            actions,
        }
        .check()
        .unwrap();
        let completed = model.study_fixed_safety_projection_delta_cache(&query, 10_000);
        let counts = completed.cache.unwrap();
        assert!(counts.hits > 0);
        assert_eq!(counts.replayed_edges, if middle_only { 1 } else { 2 });
        if failure {
            let ProjectionOutcome::Checked(Verdict::Violation(witness)) =
                completed.reference.outcome
            else {
                panic!("missing failure");
            };
            assert_eq!(witness.edges.len(), 2);
            assert_eq!(witness.edges[0].name.as_ref(), "activate");
            assert_eq!(witness.edges[1].name.as_ref(), "fail");
            if middle_only {
                assert_eq!(witness.edges[0].bindings, vec![middle]);
            }
            assert!(completed.reference.replay_work > 0);
        } else {
            assert_eq!(
                completed.reference.outcome,
                ProjectionOutcome::Checked(Verdict::Holds)
            );
            assert_eq!(
                (
                    completed.reference.stats.states,
                    completed.reference.stats.named_edges
                ),
                (4, if middle_only { 2 } else { 4 })
            );
        }
        for limit in 0..=completed.reference.stats.work + 1 {
            let ordinary = model.study_fixed_safety_projection(&query, limit);
            let cached = model
                .study_fixed_safety_projection_delta_cache(&query, limit)
                .reference;
            assert_eq!(
                cached.outcome, ordinary.outcome,
                "{failure}/{middle_only}/{limit}"
            );
            assert_eq!(
                cached.stats, ordinary.stats,
                "{failure}/{middle_only}/{limit}"
            );
            assert_eq!(
                cached.cutoff, ordinary.cutoff,
                "{failure}/{middle_only}/{limit}"
            );
            assert_eq!(
                cached.analysis_work, ordinary.analysis_work,
                "{failure}/{middle_only}/{limit}"
            );
            assert_eq!(
                cached.replay_work, ordinary.replay_work,
                "{failure}/{middle_only}/{limit}"
            );
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]

    // The guard and write read no source slots. Target accounting still has
    // to walk the untouched queue, so the read key cannot fix the edge cost.
    #[test]
    fn read_audit_equal_write_keys_can_have_different_target_costs(
        queue in proptest::collection::vec(proptest::bool::ANY, 1..5),
    ) {
        let model = Model {
            constants: vec![],
            variables: vec![Sort::Bool, Sort::Seq(Box::new(Sort::Bool), 4)],
            facts: vec![],
            init: boolean(true),
            actions: vec![step("set", boolean(true), 0, boolean(true))],
        }.check().unwrap();

        let short = vec![Value::Bool(false), Value::Seq(vec![])];
        let long = vec![
            Value::Bool(false),
            Value::Seq(queue.iter().copied().map(Value::Bool).collect()),
        ];
        let minimum = (0..=32).find(|&limit| model.successors(&short, Some(limit)).is_ok()).unwrap();
        let long_minimum = (minimum..=32)
            .find(|&limit| model.successors(&long, Some(limit)).is_ok()).unwrap();
        proptest::prop_assert_eq!(long_minimum, minimum + queue.len() as u64);
        proptest::prop_assert_eq!(
            model.successors(&long, Some(minimum)).unwrap_err(),
            Verdict::Cutoff,
        );

        proptest::prop_assert_eq!(
            model.successors(&long, Some(long_minimum - 1)).unwrap_err(),
            Verdict::Cutoff,
        );
        let edge = model.successors(&long, Some(long_minimum)).unwrap();
        proptest::prop_assert_eq!(edge.named.len(), 1);
        proptest::prop_assert_eq!(edge.named[0].target[0].clone(), Value::Bool(true));
        proptest::prop_assert_eq!(&edge.named[0].target[1], &long[1]);
    }
}

proptest::proptest! {
    #[test]
    fn read_audit_projection_agrees_with_independent_boolean_state_search(
        actions in proptest::collection::vec((0usize..2, 0u8..16, 0u8..16), 0..5),
        initial in 0u8..4,
        watched in 0usize..2,
    ) {
        fn bit(state: u8, slot: usize) -> bool {
            (state & (1 << slot)) != 0
        }
        fn valuation(state: u8) -> Expr {
            Expr::And((0..2).map(|index| eq(current(index), boolean(bit(state, index)))).collect())
        }
        fn table(mask: u8) -> Expr {
            match mask {
                0 => boolean(false),
                15 => boolean(true),
                0b1010 => current(0),
                0b0101 => no(current(0)),
                0b1100 => current(1),
                0b0011 => no(current(1)),
                _ => Expr::Or((0..4).filter(|state| bit(mask, *state as usize)).map(valuation).collect()),
            }
        }
        let query = Query::Invariant(no(current(watched)));
        let model = template(
            valuation(initial),
            vec![],
            actions.iter().enumerate().map(|(i, &(slot, guard, rhs))| {
                step(&format!("a{i}"), table(guard), slot, table(rhs))
            }).collect(),
        );
        let mut seen = BTreeSet::from([initial]);
        let mut pending = VecDeque::from([(initial, 0)]);
        let mut first_failure = None;
        while let Some((state, depth)) = pending.pop_front() {
            if bit(state, watched) {
                first_failure = Some(depth);
                break;
            }
            for &(slot, guard, rhs) in &actions {
                if bit(guard, state as usize) {
                    let target = (state & !(1 << slot)) | (u8::from(bit(rhs, state as usize)) << slot);
                    if seen.insert(target) {
                        pending.push_back((target, depth + 1));
                    }
                }
            }
        }
        let experiment = model.study_fixed_safety_projection(&query, 10_000);
        let observed = match &experiment.outcome {
            ProjectionOutcome::Checked(Verdict::Holds) => None,
            ProjectionOutcome::Checked(Verdict::Violation(witness)) => Some(witness.edges.len()),
            other => panic!("{other:?}"),
        };
        proptest::prop_assert_eq!(observed, first_failure);
    }
}
