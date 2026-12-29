use model_workbench_core::*;
use proptest::prelude::*;

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn variable(index: usize) -> Expr {
    Expr::Read(Read::Current(index))
}

fn membership(index: usize, items: Vec<Expr>) -> Expr {
    Expr::Contains(
        Box::new(Expr::MakeSet(Sort::Bool, items)),
        Box::new(variable(index)),
    )
}

fn template(width: usize, init: Expr) -> CheckedTemplate {
    Template {
        constants: vec![],
        variables: vec![Sort::Bool; width],
        facts: vec![],
        init,
        actions: vec![],
    }
    .check()
    .unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn ordered_seeds_match_the_scalar_domain(
        slot in 0usize..3, flags in any::<[bool; 3]>(),
        items in prop::collection::vec(any::<bool>(), 0..7),
        exclude in prop::option::of(any::<bool>()),
    ) {
        let mut terms = vec![membership(slot, items.iter().copied().map(boolean).collect())];
        for (i,flag) in flags.iter().enumerate() {
            if i != slot {
                terms.push(Expr::Eq(Box::new(variable(i)),Box::new(boolean(*flag))));
            }
        }
        if let Some(value) = exclude {
            terms.push(Expr::Not(Box::new(Expr::Eq(Box::new(variable(slot)), Box::new(boolean(value))))));
        }
        let mut model = template(3, Expr::And(terms));
        prop_assert!(model.execution_info().direct_initialization);
        let expected: Vec<State> = [false,true].into_iter()
            .filter(|v| items.contains(v) && Some(*v) != exclude)
            .map(|v| {
                let mut row = flags;
                row[slot] = v;
                row.into_iter().map(Value::Bool).collect()
            }).collect();
        let query = Query::Invariant(boolean(true));
        for mode in [ExecutionMode::Auto, ExecutionMode::Enumerate] {
            model.set_execution(mode);
            let session = model.pinned_execution(&query, &[], &Meter::new(None)).unwrap();
            let seeds = session.initial_states(&Meter::new(None)).unwrap();
            prop_assert_eq!(&seeds, &expected);
            for seed in &seeds {
                session.validate_initial(seed, &Meter::new(None)).unwrap();
            }
            let choice = match expected.as_slice() {
                [] => StateChoice::None,
                [state] => StateChoice::Unique(state.clone()),
                _ => StateChoice::Ambiguous,
            };
            prop_assert_eq!(session.unique_initial(&Meter::new(None)).unwrap(), choice);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn constrained_product_matches_ordered_domain_and_independent_filter(
        left in prop::collection::vec(any::<bool>(), 0..6),
        right in prop::collection::vec(any::<bool>(), 0..6),
        additional_left in prop::option::of(prop::collection::vec(any::<bool>(), 0..5)),
        relation in prop::option::of(any::<bool>()),
        fixed in any::<bool>(),
        first in 0usize..4,
    ) {
        let choices = |slot, items: &[bool]| membership(slot, items.iter().copied().map(boolean).collect());
        let mut terms = vec![
            choices(2, &right),
            Expr::Eq(Box::new(variable(1)), Box::new(boolean(fixed))),
            choices(0, &left),
        ];
        if let Some(equal) = relation {
            let comparison = Expr::Eq(Box::new(variable(0)), Box::new(variable(2)));
            terms.push(if equal { comparison } else { Expr::Not(Box::new(comparison)) });
        }
        let shift = first % terms.len();
        terms.rotate_left(shift);
        if let Some(items) = &additional_left {
            terms.push(choices(0, items));
        }

        let mut expected = Vec::new();
        for a in [false, true] {
            for b in [false, true] {
                if left.contains(&a)
                    && right.contains(&b)
                    && additional_left.as_ref().is_none_or(|items| items.contains(&a))
                    && relation.is_none_or(|equal| (a == b) == equal)
                {
                    expected.push([a, fixed, b].into_iter().map(Value::Bool).collect::<State>());
                }
            }
        }

        let mut model = template(3, Expr::And(terms));
        prop_assert!(model.execution_info().direct_initialization);
        let query = Query::Invariant(boolean(false));
        for mode in [ExecutionMode::Auto, ExecutionMode::Enumerate] {
            model.set_execution(mode);
            let session = model.pinned_execution(&query, &[], &Meter::new(None)).unwrap();
            prop_assert_eq!(session.initial_states(&Meter::new(None)).unwrap(), expected.clone());
            for state in &expected {
                session.validate_initial(state, &Meter::new(None)).unwrap();
            }
        }
    }
}

#[test]
fn large_product_can_stop_after_the_second_seed() {
    // The product of 65 Boolean axes exceeds u64::MAX. The session should
    // neither compute that product nor enumerate beyond the second seed.
    let init = Expr::And(
        (0..65)
            .rev()
            .map(|field| membership(field, vec![boolean(true), boolean(false)]))
            .collect(),
    );
    let model = template(65, init);
    assert!(model.execution_info().direct_initialization);
    let query = Query::Invariant(boolean(true));
    let session = model
        .pinned_execution(&query, &[], &Meter::new(None))
        .unwrap();
    assert_eq!(
        session.unique_initial(&Meter::new(Some(10_000))),
        Ok(StateChoice::Ambiguous)
    );
}

#[test]
fn every_incomplete_prefix_is_a_cutoff() {
    let model = template(
        2,
        Expr::And(vec![
            membership(1, vec![boolean(true), boolean(false)]),
            membership(0, vec![boolean(true), boolean(false), boolean(true)]),
        ]),
    );
    let query = Query::Invariant(boolean(true));
    let session = model
        .pinned_execution(&query, &[], &Meter::new(None))
        .unwrap();
    let full = Meter::new(None);
    assert_eq!(session.unique_initial(&full), Ok(StateChoice::Ambiguous));
    for limit in 0..full.work() {
        let meter = Meter::new(Some(limit));
        assert_eq!(session.unique_initial(&meter), Err(ReplayError::Cutoff));
        assert_eq!(meter.work(), limit);
    }
    assert_eq!(
        session.unique_initial(&Meter::new(Some(full.work()))),
        Ok(StateChoice::Ambiguous)
    );
}

#[test]
fn dependencies_partial_terms_and_missing_fields_retain_enumeration() {
    let head = Expr::Head(Box::new(Expr::Literal(
        Sort::Seq(Box::new(Sort::Bool), 0),
        Value::Seq(vec![]),
    )));
    for (width, init) in [
        (1, membership(0, vec![variable(0)])),
        (2, membership(0, vec![boolean(false)])),
        (1, Expr::And(vec![head.clone(), membership(0, vec![])])),
        (1, Expr::And(vec![membership(0, vec![]), head])),
    ] {
        let mut model = template(width, init);
        assert!(!model.execution_info().direct_initialization);
        let query = Query::Invariant(boolean(true));
        let seeds = |m: &CheckedTemplate| {
            m.pinned_execution(&query, &[], &Meter::new(None))
                .unwrap()
                .initial_states(&Meter::new(None))
        };
        let actual = seeds(&model);
        model.set_execution(ExecutionMode::Enumerate);
        assert_eq!(actual, seeds(&model));
    }
}

#[test]
fn each_binding_supplies_its_own_set_and_collapsed_duplicates_are_unique() {
    let model = Template {
        constants: vec![(Sort::Bool, None)],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: membership(0, vec![Expr::Read(Read::Constant(0)), boolean(false)]),
        actions: vec![],
    }
    .check()
    .unwrap();
    assert!(model.execution_info().direct_initialization);
    let query = Query::Invariant(boolean(true));
    for flag in [true, false, true] {
        let pin = [Value::Bool(flag)];
        let session = model
            .pinned_execution(&query, &pin, &Meter::new(None))
            .unwrap();
        let expected = if flag {
            StateChoice::Ambiguous
        } else {
            StateChoice::Unique(vec![Value::Bool(false)])
        };
        assert_eq!(session.unique_initial(&Meter::new(None)), Ok(expected));
    }
}

#[test]
fn second_seed_remains_visible_to_temporal_and_reduced_search() {
    let mut model = template(
        2,
        Expr::And(vec![
            membership(0, vec![boolean(false)]),
            membership(1, vec![boolean(true), boolean(false)]),
        ]),
    );
    let temporal = TemporalQuery {
        responses: vec![Response {
            binders: vec![],
            trigger: variable(1),
            response: boolean(false),
        }],
        fairness: vec![],
    };
    let first = model.run_temporal(&temporal, &Meter::new(None));
    assert!(matches!(first.verdict, TemporalVerdict::Violation(_)));
    #[cfg(feature = "behavioral-reduction-study")]
    {
        let query = Query::Invariant(Expr::Not(Box::new(variable(1))));
        let reduced = model.study_fixed_safety_projection(&query, 10_000);
        assert!(matches!(
            reduced.outcome,
            ProjectionOutcome::Checked(Verdict::Violation(_))
        ));
        assert!(reduced.replay_work > 0);
    }
    model.set_execution(ExecutionMode::Enumerate);
    assert_eq!(
        first.verdict,
        model.run_temporal(&temporal, &Meter::new(None)).verdict
    );
}

#[cfg(feature = "shared-safety-study")]
#[test]
fn shared_search_retains_per_property_seed_order_and_work() {
    let model = Model {
        constants: vec![],
        variables: vec![Sort::Bool; 2],
        facts: vec![],
        init: Expr::And(vec![
            membership(0, vec![boolean(true), boolean(false)]),
            membership(1, vec![boolean(true), boolean(false)]),
        ]),
        actions: vec![],
    }
    .check()
    .unwrap();
    let first = Query::Invariant(variable(0));
    let second = Query::Invariant(Expr::Not(Box::new(variable(0))));
    let requests = [(&first, 10_000), (&second, 10_000)];
    let shared = model.run_shared_safety(&requests).unwrap();
    assert_eq!(shared.results.len(), 2);
    for (row, (query, limit)) in shared.results.iter().zip(requests) {
        let reference = model.run(query, Some(limit));
        assert_eq!(row.verdict, reference.verdict);
        assert_eq!(row.stats, reference.stats);
        let Verdict::Violation(witness) = &row.verdict else {
            panic!("missing initial violation")
        };
        assert!(model.validate_witness(query, witness, None).0.is_ok());
    }
}

#[cfg(feature = "branch-observation-study")]
#[test]
fn speculative_candidates_cannot_exercise_skipped_conditions() {
    let marked = || Expr::ObserveCondition(0, Box::new(boolean(true)));
    let query = Query::Invariant(boolean(true));
    for terms in [
        vec![membership(0, vec![marked()])],
        vec![
            Expr::Eq(Box::new(variable(0)), Box::new(marked())),
            membership(1, vec![boolean(false)]),
        ],
        vec![Expr::Eq(Box::new(variable(0)), Box::new(marked()))],
    ] {
        let mut model = template(
            terms.len(),
            Expr::And(std::iter::once(boolean(false)).chain(terms).collect()),
        );
        for mode in [ExecutionMode::Enumerate, ExecutionMode::Auto] {
            model.set_execution(mode);
            let session = model
                .pinned_execution(&query, &[], &Meter::new(None))
                .unwrap();
            let meter = Meter::new(None).with_branch_sites(1);
            assert!(session.initial_states(&meter).unwrap().is_empty());
            assert_eq!(meter.observed_branches(0), 0, "{mode:?}");
        }
    }
}

#[cfg(feature = "branch-observation-study")]
#[test]
fn rejected_relation_cannot_exercise_a_skipped_assignment() {
    let model = Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: variable(0),
        actions: vec![Action {
            name: "skipped".into(),
            parameters: vec![],
            step: Step::Relation(Expr::And(vec![
                boolean(false),
                Expr::Eq(
                    Box::new(Expr::Read(Read::Next(0))),
                    Box::new(Expr::ObserveCondition(0, Box::new(boolean(true)))),
                ),
            ])),
        }],
    }
    .check()
    .unwrap();
    let meter = Meter::new(None).with_branch_sites(1);
    let report = model.run(&Query::Invariant(boolean(true)), &meter);
    assert_eq!(report.verdict, Verdict::Holds);
    assert_eq!(meter.observed_branches(0), 0);
}
