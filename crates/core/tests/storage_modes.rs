//! Storage backend changes cannot alter the model checker's observable graph.
use model_workbench_core::{Action, Expr, Model, Query, Read, Sort, Step, StorageMode, Value};
use proptest::{prelude::*, test_runner::RngSeed};
use std::sync::Arc;

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}
fn read(slot: Read) -> Expr {
    Expr::Read(slot)
}
fn toggle_model(keys: Sort, initial: Expr, guard: Expr) -> Model {
    let map = Sort::Map(Box::new(keys.clone()), Box::new(Sort::Bool));
    let current = || read(Read::Current(0));
    let key = || read(Read::Binding(0));
    Model {
        constants: vec![],
        variables: vec![map],
        facts: vec![],
        init: Expr::Eq(Box::new(current()), Box::new(initial)),
        actions: vec![Action {
            name: "Toggle".into(),
            parameters: vec![keys],
            step: Step::Update {
                guard,
                writes: vec![(
                    0,
                    Expr::Put(
                        Box::new(current()),
                        Box::new(key()),
                        Box::new(Expr::Not(Box::new(Expr::Get(
                            Box::new(current()),
                            Box::new(key()),
                        )))),
                    ),
                )],
            },
        }],
    }
}
fn compare_run(
    auto: &model_workbench_core::CheckedModel,
    generic: &model_workbench_core::CheckedModel,
    query: &Query,
    limit: Option<u64>,
) {
    let a = auto.run(query, limit);
    let g = generic.run(query, limit);
    assert_eq!(a.verdict, g.verdict);
    assert_eq!(a.stats, g.stats);
    assert_eq!(a.states, g.states);
}
#[test]
fn record_and_set_key_toggle_cohorts_have_sixteen_states_and_sixty_four_named_edges() {
    for keys in [
        Sort::Record(vec![Sort::Bool, Sort::Bool]),
        Sort::Set(Box::new(Sort::Bool)),
    ] {
        let model = toggle_model(
            keys.clone(),
            Expr::Tabulate(keys, Box::new(boolean(false))),
            boolean(true),
        );
        let auto = model.clone().check_with_storage(StorageMode::Auto).unwrap();
        let generic = model.check_with_storage(StorageMode::Generic).unwrap();
        let query = Query::Reachable(boolean(false));
        let report = auto.run(&query, None);
        assert_eq!(report.stats.states, 16);
        assert_eq!(report.stats.named_edges, 64);
        compare_run(&auto, &generic, &query, None);
        for state in &report.states {
            let a = auto.successors(state, None).unwrap();
            let g = generic.successors(state, None).unwrap();
            assert_eq!(a, g);
            for edge in &a.named {
                assert_eq!(auto.allows(state, edge), generic.allows(state, edge));
            }
        }
        for budget in [
            0,
            1,
            2,
            7,
            report.stats.work / 2,
            report.stats.work - 1,
            report.stats.work,
            report.stats.work + 1,
        ] {
            compare_run(&auto, &generic, &query, Some(budget));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128, failure_persistence: None,
        rng_seed: RngSeed::Fixed(0xd3a5_e570_2026), ..ProptestConfig::default()
    })]
    #[test]
    fn seeded_models_preserve_errors_graph_discovery_witnesses_replay_and_cutoffs(
        width in 1usize..=4, initial_bits in any::<u8>(), enabled_bits in any::<u8>(),
        error_kind in 0u8..4, sampled_budget in 0u64..4000,
    ) {
        let keys = Sort::Atom { name: "Key".into(), size: width };
        let body = Arc::new(read(Read::Binding(0)));
        let entries = (0..width).map(|i| {
            let ordinal = if error_kind == 1 { 0 } else { i };
            let key = Expr::Literal(keys.clone(), Value::Atom("Key".into(), ordinal));
            let value = if error_kind == 2 && i == 0 {
                Expr::Head(Box::new(Expr::MakeSeq(Sort::Bool, 0, vec![])))
            } else { Expr::Call(vec![boolean(initial_bits & (1 << i) != 0)], Arc::clone(&body)) };
            (key, value)
        }).collect();
        let initial = Expr::MakeMap(keys.clone(), Sort::Bool, entries);
        let enabled = Expr::MakeSet(keys.clone(), (0..width).filter(|i| enabled_bits & (1 << i) != 0)
            .map(|i| Expr::Literal(keys.clone(), Value::Atom("Key".into(), i))).collect());
        let guard = Expr::Contains(Box::new(enabled), Box::new(read(Read::Binding(0))));
        let mut model = toggle_model(keys.clone(), initial, guard);
        if error_kind == 3 {
            // Deliberately malformed public value: nominally foreign keys have
            // the same ordinals, but must fail before a dense layout is used.
            model.constants.push((keys, Value::Atom("Foreign".into(), 0)));
        }
        let a = model.clone().check_with_storage(StorageMode::Auto);
        let g = model.check_with_storage(StorageMode::Generic);
        match (a, g) {
            (Ok(a), Ok(g)) => {
                let query = Query::Reachable(boolean(false));
                let complete = a.run(&query, None);
                compare_run(&a, &g, &query, None);
                let work = complete.stats.work;
                if work <= 1000 {
                    for budget in 0..=work { compare_run(&a, &g, &query, Some(budget)); }
                } else {
                    for budget in [0, 1, sampled_budget, work / 2, work - 1, work, work + 1] {
                        compare_run(&a, &g, &query, Some(budget));
                    }
                }
                let target = Query::Reachable(Expr::Get(Box::new(read(Read::Current(0))),
                    Box::new(Expr::Literal(Sort::Atom { name: "Key".into(), size: width }, Value::Atom("Key".into(), width - 1)))));
                let found = a.run(&target, None);
                compare_run(&a, &g, &target, None);
                if let model_workbench_core::Verdict::Found(witness) = found.verdict {
                    prop_assert_eq!(a.validate_witness(&target, &witness, None), g.validate_witness(&target, &witness, None));
                }
            }
            (Err(a), Err(g)) => prop_assert_eq!(a, g),
            (a, g) => prop_assert!(false, "backend-dependent construction: {a:?}, {g:?}"),
        }
    }
}
