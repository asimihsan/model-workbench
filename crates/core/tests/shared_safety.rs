#![cfg(feature = "shared-safety-study")]

use model_workbench_core::*;
use proptest::prelude::*;

fn bit(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn read(axis: Read) -> Expr {
    Expr::Read(axis)
}

fn not(value: Expr) -> Expr {
    Expr::Not(Box::new(value))
}

fn eq(left: Expr, right: Expr) -> Expr {
    Expr::Eq(Box::new(left), Box::new(right))
}

fn partial() -> Expr {
    Expr::Head(Box::new(Expr::Literal(
        Sort::Seq(Box::new(Sort::Bool), 1),
        Value::Seq(vec![]),
    )))
}

fn graph(edges: u8, seeds: u8, admitted: bool, bad_guard: bool) -> CheckedModel {
    // Edges 0–3 and 4–7 use different names for the same four state pairs.
    // This retains distinct transitions across self-loops and revisits.
    let actions = ["first", "second"]
        .into_iter()
        .enumerate()
        .map(|(id, name)| Action {
            name: name.into(),
            parameters: vec![],
            step: Step::Relation(Expr::Or(
                (0..4)
                    .filter(|edge| edges & (1 << (id * 4 + edge)) != 0)
                    .map(|edge| {
                        Expr::And(vec![
                            eq(read(Read::Current(0)), bit(edge & 2 != 0)),
                            eq(read(Read::Next(0)), bit(edge & 1 != 0)),
                        ])
                    })
                    .collect(),
            )),
        })
        .chain(std::iter::once(Action {
            name: "tail".into(),
            parameters: vec![Sort::Bool; 4],
            step: Step::Update {
                guard: if bad_guard { partial() } else { bit(false) },
                writes: vec![],
            },
        }))
        .collect();
    Model {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![bit(admitted)],
        init: Expr::Or(
            (0..2)
                .filter(|seed| seeds & (1 << seed) != 0)
                .map(|seed| eq(read(Read::Current(0)), bit(seed != 0)))
                .collect(),
        ),
        actions,
    }
    .check()
    .unwrap()
}

fn compare(model: &CheckedModel, requests: &[(&Query, u64)]) -> SharedSafetyBatch {
    let shared = model.run_shared_safety(requests).unwrap();
    assert_eq!(shared.results.len(), requests.len());
    for (result, &(query, limit)) in shared.results.iter().zip(requests) {
        let ordinary = model.run(query, Some(limit));
        assert_eq!(result.verdict, ordinary.verdict, "{query:?} at {limit}");
        assert_eq!(result.stats, ordinary.stats, "{query:?} at {limit}");
        if let Verdict::Violation(witness) = &result.verdict {
            assert!(model.validate_witness(query, witness, None).0.is_ok());
        }
    }
    shared
}

fn safety_queries() -> [Query; 3] {
    [
        Query::Invariant(not(read(Read::Current(0)))),
        Query::TransitionInvariant(Expr::Or(vec![
            not(read(Read::Current(0))),
            read(Read::Next(0)),
        ])),
        Query::Invariant(bit(true)),
    ]
}

#[test]
fn every_budget_boundary_in_two_state_graphs_matches_the_isolated_search() {
    let queries = safety_queries();
    for edges in 0..16 {
        for seeds in 0..4 {
            let mut model = graph(edges, seeds, true, false);
            for execution in [ExecutionMode::Auto, ExecutionMode::Enumerate] {
                model.set_execution(execution);
                let complete = queries
                    .iter()
                    .map(|query| model.run(query, None).stats.work)
                    .max()
                    .unwrap();
                for limit in 0..=complete + 1 {
                    compare(
                        &model,
                        &[
                            (&queries[0], limit),
                            (&queries[1], complete),
                            (&queries[2], limit),
                        ],
                    );
                    compare(
                        &model,
                        &[
                            (&queries[2], complete),
                            (&queries[1], limit),
                            (&queries[0], complete),
                        ],
                    );
                }
            }
        }
    }
}

fn predicate(transition: bool) -> impl Strategy<Value = Expr> {
    let mut atoms = vec![
        any::<bool>().prop_map(bit).boxed(),
        Just(read(Read::Current(0))).boxed(),
        Just(partial()).boxed(),
    ];
    if transition {
        atoms.push(Just(read(Read::Next(0))).boxed());
    }
    prop::strategy::Union::new(atoms).prop_recursive(2, 8, 3, |inner| {
        prop_oneof![
            inner.clone().prop_map(not),
            (inner.clone(), inner.clone()).prop_map(|(a, b)| eq(a, b)),
            prop::collection::vec(inner, 0..3).prop_map(Expr::And),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn independently_retires_diagnostics_and_cutoffs_without_losing_other_results(
        edges in any::<u8>(),
        seeds in 0..4u8,
        admitted in any::<bool>(),
        bad_guard in any::<bool>(),
        state in predicate(false),
        step in predicate(true),
        a in 0..256u64,
        b in 0..256u64,
    ) {
        let model = graph(edges, seeds, admitted, bad_guard);
        let state = Query::Invariant(state);
        let step = Query::TransitionInvariant(step);
        let total = Query::Invariant(bit(true));
        compare(&model, &[(&state, a), (&step, b), (&total, 10_000)]);
        compare(&model, &[(&total, b), (&step, a), (&state, 10_000)]);
    }
}

#[test]
fn one_physical_walk_covers_all_named_edges_for_exhausted_siblings() {
    let model = graph(0b1111_1111, 1, true, false);
    let state = Query::Invariant(bit(true));
    let step = Query::TransitionInvariant(bit(true));
    let shared = compare(&model, &[(&state, 10_000), (&step, 10_000)]);
    assert_eq!(shared.generated_edges, 8);
    assert_eq!(shared.results[0].stats.named_edges, 8);
    assert_eq!(shared.results[1].stats.named_edges, 8);
    assert!(shared.traversal_work < shared.results[0].stats.work);
}

#[test]
fn only_safety_queries_share_and_the_physical_budget_ignores_retired_rows() {
    let model = graph(0, 1, true, false);
    let reachable = Query::Reachable(bit(true));
    assert!(model.run_shared_safety(&[(&reachable, 1000)]).is_none());
    let early = Query::Invariant(bit(false));
    let holds = Query::Invariant(bit(true));
    let shared = compare(&model, &[(&early, 10_000), (&holds, 22)]);
    assert!(matches!(shared.results[0].verdict, Verdict::Violation(_)));
    assert_eq!(shared.results[1].verdict, Verdict::Cutoff);
    assert!(shared.traversal_work <= 22);
}

#[test]
fn the_physical_limit_stops_seed_enumeration_without_callbacks() {
    let model = Model {
        constants: vec![],
        variables: vec![Sort::Bool; 20],
        facts: vec![],
        init: bit(false),
        actions: vec![],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(bit(true));
    let shared = compare(&model, &[(&query, 1), (&query, 64)]);
    assert_eq!(shared.results[0].verdict, Verdict::Cutoff);
    assert_eq!(shared.results[1].verdict, Verdict::Cutoff);
    assert_eq!(shared.results[1].stats.work, 64);
    assert_eq!(shared.results[1].stats.states, 0);
    assert_eq!(shared.generated_edges, 0);
    assert!(shared.traversal_work < 64);
}

#[test]
fn ordinary_admission_and_initialized_prefix_counts_match_at_every_cutoff() {
    let vertex = Sort::Atom {
        name: "Vertex".into(),
        size: 2,
    };
    let edge_sort = Sort::Set(Box::new(Sort::Record(vec![vertex.clone(), vertex])));
    let queries = [
        Query::Invariant(partial()),
        Query::Invariant(not(read(Read::Current(0)))),
        Query::TransitionInvariant(not(read(Read::Next(0)))),
        Query::Invariant(bit(true)),
    ];
    for cycle in [false, true] {
        for initial in [false, true] {
            let edges = if cycle {
                vec![Value::Record(vec![Value::Atom("Vertex".into(), 0); 2])]
            } else {
                vec![]
            };
            let mut model = Template {
                constants: vec![(
                    edge_sort.clone(),
                    Some(Value::Set(edges.into_iter().collect())),
                )],
                variables: vec![Sort::Bool],
                facts: vec![Expr::Acyclic(Box::new(read(Read::Constant(0))))],
                init: Expr::And(vec![bit(initial), not(read(Read::Current(0)))]),
                actions: vec![Action {
                    name: "set".into(),
                    parameters: vec![],
                    step: Step::Update {
                        guard: bit(true),
                        writes: vec![(0, bit(true))],
                    },
                }],
            }
            .check()
            .unwrap();

            for generation in [GenerationMode::Auto, GenerationMode::Generic] {
                let setup = Meter::new(Some(10_000));
                model.set_generation(generation, &setup).unwrap();
                let max = queries
                    .iter()
                    .map(|query| model.run(query, &Meter::new(None)).stats.work)
                    .max()
                    .unwrap()
                    + setup.work();
                for limit in setup.work()..=max + 1 {
                    let budgets = [limit, max, limit, max];
                    let requests: Vec<_> = queries
                        .iter()
                        .zip(budgets)
                        .map(|(query, limit)| SharedInstanceRequest {
                            query,
                            limit,
                            setup_work: setup.work(),
                        })
                        .collect();
                    let (shared, physical) = model.measure_shared_instances(&requests).unwrap();
                    // The last query can pay through exhaustion. With facts and
                    // a seed, set generates one change and one self-loop.
                    assert_eq!(physical.named_edges, if cycle || !initial { 0 } else { 2 });
                    for ((query, limit), checked) in queries.iter().zip(budgets).zip(shared) {
                        let ordinary_meter = Meter::new(Some(limit));
                        model.set_generation(generation, &ordinary_meter).unwrap();
                        let ordinary = model.run(query, &ordinary_meter);
                        assert_eq!(
                            checked.verdict, ordinary.verdict,
                            "budget {limit}, {query:?}"
                        );
                        assert_eq!(checked.stats, ordinary.stats, "budget {limit}, {query:?}");
                        assert_eq!(
                            checked.initialization_cutoff, ordinary.initialization_cutoff,
                            "budget {limit}, {query:?}"
                        );
                        assert_eq!(
                            checked.instances, ordinary.instances,
                            "budget {limit}, {query:?}"
                        );
                        assert_eq!(
                            checked.constants, ordinary.constants,
                            "budget {limit}, {query:?}"
                        );
                    }
                }
            }
        }
    }
}
