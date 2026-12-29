//! Check the facts a work cutoff can establish against independent FIFO layers.

use std::collections::VecDeque;

use model_workbench_core::{
    Action, CheckedLayer, CheckedTemplate, Expr, InvariantInstanceProgress, Meter, Query, Read,
    Sort, Step, Template, Value, Verdict,
};
use proptest::prelude::*;

fn atom(vertex: usize) -> Value {
    Value::Atom("Vertex".into(), vertex)
}

fn lit_bool(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn model(arcs: &[Vec<usize>], seeds: &[usize], variable_instance: bool) -> CheckedTemplate {
    let sort = Sort::Atom {
        name: "Vertex".into(),
        size: arcs.len(),
    };
    let mut actions: Vec<_> = arcs
        .iter()
        .enumerate()
        .flat_map(|(from, next)| next.iter().map(move |&to| (from, to)))
        .map(|(from, to)| Action {
            name: format!("edge_{from}_{to}").into(),
            parameters: vec![],
            step: Step::Update {
                guard: Expr::Eq(
                    Box::new(Expr::Read(Read::Current(0))),
                    Box::new(Expr::Literal(sort.clone(), atom(from))),
                ),
                writes: vec![(0, Expr::Literal(sort.clone(), atom(to)))],
            },
        })
        .collect();
    // Exhaustion can require work even after the last enabled edge.
    actions.push(Action {
        name: "disabled".into(),
        parameters: vec![],
        step: Step::Update {
            guard: lit_bool(false),
            writes: vec![],
        },
    });
    Template {
        constants: if variable_instance {
            vec![(Sort::Bool, None)]
        } else {
            vec![]
        },
        facts: vec![],
        variables: vec![sort.clone()],
        init: Expr::Or(
            seeds
                .iter()
                .map(|&vertex| {
                    Expr::Eq(
                        Box::new(Expr::Read(Read::Current(0))),
                        Box::new(Expr::Literal(sort.clone(), atom(vertex))),
                    )
                })
                .collect(),
        ),
        actions,
    }
    .check()
    .unwrap()
}

fn independent_layers(arcs: &[Vec<usize>], seeds: &[usize]) -> (Vec<usize>, Vec<Vec<usize>>) {
    let mut discovered = seeds.to_vec();
    let mut pending: VecDeque<_> = seeds.iter().map(|&seed| (seed, 0)).collect();
    let mut layers = Vec::<Vec<_>>::new();
    while let Some((source, depth)) = pending.pop_front() {
        if layers.len() == depth {
            layers.push(Vec::new());
        }
        layers[depth].push(source);
        for &target in &arcs[source] {
            if !discovered.contains(&target) {
                discovered.push(target);
                pending.push_back((target, depth + 1));
            }
        }
    }
    (discovered, layers)
}

fn assert_active_progress(
    progress: &InvariantInstanceProgress,
    arcs: &[Vec<usize>],
    seeds: &[usize],
    order: &[usize],
    layers: &[Vec<usize>],
    emitted_edges: u64,
) {
    let discovered = progress.discovered as usize;
    let expanded = progress.fully_expanded as usize;
    assert_eq!(progress.discovered, progress.predicate_checked);
    assert_eq!(
        progress.discovered,
        progress.fully_expanded + progress.waiting + u64::from(progress.partial_source.is_some()),
    );
    if !progress.initial_states_complete {
        assert!(discovered <= seeds.len());
        assert_eq!(expanded, 0);
        assert!(progress.partial_source.is_none());
        assert!(progress.recent_checked_layers.is_empty());
        assert_eq!(emitted_edges, 0);
        return;
    }
    assert!(discovered >= seeds.len());
    let source = progress.partial_source.expect("cutoff during expansion");
    assert_eq!(source.ordinal, progress.fully_expanded);
    let mut required_expansions = 0;
    let mut oracle_checked = Vec::new();
    for (depth, layer) in layers.iter().enumerate() {
        if required_expansions > expanded {
            break;
        }
        oracle_checked.push(CheckedLayer {
            depth: depth as u64,
            states: layer.len() as u64,
        });
        required_expansions += layer.len();
    }
    assert_eq!(source.depth, oracle_checked.last().unwrap().depth);
    assert_eq!(
        progress.recent_checked_layers,
        oracle_checked[oracle_checked.len().saturating_sub(4)..]
    );

    // Emitted edges include a target whose new predicate evaluation might
    // have been interrupted. All earlier emitted targets were processed.
    let fully_emitted: usize = order[..expanded].iter().map(|&v| arcs[v].len()).sum();
    let partial = emitted_edges as usize - fully_emitted;
    assert!(partial <= arcs[order[expanded]].len());
    let expected_discovered = |partial: usize| {
        let mut found = seeds.to_vec();
        let finished_targets = order[..expanded].iter().flat_map(|&v| &arcs[v]);
        for &target in finished_targets.chain(&arcs[order[expanded]][..partial]) {
            if !found.contains(&target) {
                found.push(target);
            }
        }
        found.len()
    };
    assert!(
        discovered == expected_discovered(partial)
            || discovered == expected_discovered(partial.saturating_sub(1)),
        "interruption reported the wrong discovery prefix",
    );
}

prop_compose! {
    fn tiny_graph()
        (size in 1_usize..=4)
        (
            size in Just(size),
            edges in prop::collection::vec(any::<bool>(), size * size),
            seeds in 1_u8..(1_u8 << size),
            bad in prop::option::of(0..size),
        ) -> (Vec<Vec<usize>>, Vec<usize>, Option<usize>) {
            let arcs = (0..size).map(|from| {
                (0..size).filter(|&to| edges[from * size + to]).collect()
            }).collect();
            let seeds = (0..size).filter(|&v| seeds & (1 << v) != 0).collect();
            (arcs, seeds, bad)
        }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn cutoffs_preserve_exploration_and_report_only_complete_layers(
        (arcs, seeds, bad) in tiny_graph(),
    ) {
        let checker = model(&arcs, &seeds, false);
        let (order, layers) = independent_layers(&arcs, &seeds);
        let predicate = match bad {
            Some(bad) => Expr::Not(Box::new(Expr::Eq(
                Box::new(Expr::Read(Read::Current(0))),
                Box::new(Expr::Literal(
                    Sort::Atom { name: "Vertex".into(), size: arcs.len() },
                    atom(bad),
                )),
            ))),
            None => lit_bool(true),
        };
        let query = Query::Invariant(predicate);
        let complete = checker.run(&query, &Meter::new(None));
        let bad_depth = bad.and_then(|v| layers.iter().position(|layer| layer.contains(&v)));
        if let Some(depth) = bad_depth {
            let Verdict::Violation(witness) = &complete.verdict else {
                panic!("expected violation at depth {depth}");
            };
            prop_assert_eq!(witness.edges.len(), depth);
        } else {
            prop_assert_eq!(&complete.verdict, &Verdict::Holds);
        }
        for limit in 0..=complete.stats.work {
            let (observed, progress) =
                checker.run_with_invariant_progress(&query, None, &Meter::new(Some(limit)));
            let ordinary = checker.run(&query, &Meter::new(Some(limit)));
            prop_assert_eq!(&observed.verdict, &ordinary.verdict);
            prop_assert_eq!(&observed.stats, &ordinary.stats);
            prop_assert_eq!(&observed.instances, &ordinary.instances);
            prop_assert_eq!(&observed.constants, &ordinary.constants);

            let interrupted = progress.as_ref()
                .and_then(|snapshot| snapshot.active.as_ref())
                .filter(|active| !active.initial_states_complete)
                .map(|active| active.discovered as usize);
            prop_assert_eq!(ordinary.initialization_cutoff, interrupted);
            prop_assert_eq!(observed.initialization_cutoff, interrupted);

            if ordinary.verdict == Verdict::Cutoff {
                let progress = progress.expect("missing cutoff progress");
                prop_assert_eq!(progress.completed_instances, 0);
                if let Some(active) = progress.active {
                    prop_assert_eq!(active.discovered as usize, ordinary.stats.states);
                    assert_active_progress(&active, &arcs, &seeds, &order, &layers, ordinary.stats.named_edges);
                    if let Some(depth) = bad_depth {
                        prop_assert!(active.recent_checked_layers.iter().all(|layer| layer.depth < depth as u64));
                    }
                } else {
                    prop_assert_eq!(ordinary.stats.states, 0);
                    prop_assert_eq!(ordinary.stats.named_edges, 0);
                }
            } else {
                prop_assert!(progress.is_none());
            }
        }
    }
}

#[test]
fn checking_a_target_does_not_certify_its_layer_before_parent_expansion_exhausts() {
    let checker = model(&[vec![1], vec![]], &[0], false);
    let query = Query::Invariant(lit_bool(true));
    let complete = checker.run(&query, &Meter::new(None));
    let interrupted = (0..complete.stats.work)
        .find_map(|limit| {
            let (_, progress) =
                checker.run_with_invariant_progress(&query, None, &Meter::new(Some(limit)));
            let active = progress?.active?;
            (active.discovered == 2 && active.fully_expanded == 0).then_some(active)
        })
        .expect("target checked before the trailing disabled action");
    assert_eq!(interrupted.waiting, 1);
    assert_eq!(interrupted.partial_source.unwrap().ordinal, 0);
    assert_eq!(
        interrupted.recent_checked_layers,
        [CheckedLayer {
            depth: 0,
            states: 1
        }]
    );
}

#[test]
fn empty_initial_search_never_claims_a_completed_depth() {
    let checker = model(&[vec![]], &[], false);
    let query = Query::Invariant(lit_bool(true));
    let complete = checker.run(&query, &Meter::new(None));
    assert_eq!(complete.verdict, Verdict::NoInitialState);
    let mut saw_active = false;
    for limit in 0..complete.stats.work {
        let (_, progress) =
            checker.run_with_invariant_progress(&query, None, &Meter::new(Some(limit)));
        if let Some(active) = progress.and_then(|progress| progress.active) {
            saw_active = true;
            assert_eq!(active.discovered, 0);
            assert!(!active.initial_states_complete);
            assert!(active.recent_checked_layers.is_empty());
        }
    }
    assert!(saw_active);
}

#[test]
fn progress_clears_between_instances_and_retains_only_recent_layers() {
    let query = Query::Invariant(lit_bool(true));
    let arcs = [vec![1], vec![2], vec![3], vec![4], vec![5], vec![6], vec![]];
    let checker = model(&arcs, &[0], true);
    let complete = checker.run(&query, &Meter::new(None));
    assert_eq!(complete.instances.admissible, 2);
    let mut saw_between = false;
    let mut saw_long_chain = false;
    for limit in 0..complete.stats.work {
        let (report, progress) =
            checker.run_with_invariant_progress(&query, None, &Meter::new(Some(limit)));
        let Some(progress) = progress else { continue };
        let interrupted = progress
            .active
            .as_ref()
            .filter(|active| !active.initial_states_complete)
            .map(|active| active.discovered as usize);
        assert_eq!(report.initialization_cutoff, interrupted);
        if progress.completed_instances == 1 && progress.active.is_none() {
            saw_between = true;
        }
        if let Some(active) = progress.active
            && active
                .partial_source
                .is_some_and(|source| source.depth == 6)
        {
            saw_long_chain = true;
            let depths: Vec<_> = active
                .recent_checked_layers
                .iter()
                .map(|layer| layer.depth)
                .collect();
            assert_eq!(depths, [3, 4, 5, 6]);
        }
    }
    assert!(saw_between);
    assert!(saw_long_chain);

    let fixed = [Value::Bool(true)];
    let pinned = checker.run_pinned(&query, &fixed, &Meter::new(None));
    let (observed, progress) = checker.run_with_invariant_progress(
        &query,
        Some(&fixed),
        &Meter::new(Some(pinned.stats.work - 1)),
    );
    let ordinary = checker.run_pinned(&query, &fixed, &Meter::new(Some(pinned.stats.work - 1)));
    assert_eq!(observed.verdict, Verdict::Cutoff);
    assert_eq!(observed.verdict, ordinary.verdict);
    assert_eq!(observed.stats, ordinary.stats);
    assert_eq!(progress.unwrap().completed_instances, 0);
}
