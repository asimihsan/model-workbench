#![cfg(feature = "behavioral-reduction-study")]

use model_workbench_core::{
    Action, BindingExecution, BindingStrategy, BindingStrategyCounts, EmptyGroupCacheLimits, Expr,
    Meter, OrderedAtomPartition, OrderedAtomSwap, PrefixCounts, ProjectionOutcome, Query, Read,
    Sort, Step, Template, TransitionCacheAvailability, TransitionCacheExecution,
    TransitionCacheKind, Value, Verdict,
};

fn current(slot: usize) -> Expr {
    Expr::Read(Read::Current(slot))
}

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn equal(left: Expr, right: Expr) -> Expr {
    Expr::Eq(Box::new(left), Box::new(right))
}

fn contains(tag: bool) -> Expr {
    Expr::Contains(
        Box::new(current(0)),
        Box::new(Expr::Record(vec![
            Expr::Read(Read::Binding(0)),
            boolean(tag),
        ])),
    )
}

#[test]
fn indexed_empty_hits_preserve_counters_and_every_budget_boundary() {
    let record = Sort::Record(vec![Sort::Bool; 2]);
    let queue = Sort::Seq(Box::new(record), 1);
    let initial = Value::Seq(vec![Value::Record(vec![
        Value::Bool(false),
        Value::Bool(true),
    ])]);
    let template = Template {
        constants: vec![],
        variables: vec![
            queue.clone(),
            Sort::Bool,
            Sort::Atom {
                name: "A".into(),
                size: 2,
            },
        ],
        facts: vec![],
        init: Expr::And(vec![
            equal(current(0), Expr::Literal(queue, initial)),
            Expr::Not(Box::new(current(1))),
        ]),
        actions: vec![
            Action {
                name: "noMatchingRecord".into(),
                parameters: vec![Sort::Bool],
                step: Step::Update {
                    guard: contains(false),
                    writes: vec![],
                },
            },
            Action {
                name: "rejectIndexedCandidate".into(),
                parameters: vec![Sort::Bool],
                step: Step::Update {
                    guard: Expr::And(vec![contains(true), boolean(false)]),
                    writes: vec![],
                },
            },
            Action {
                name: "rejectPrefix".into(),
                parameters: vec![Sort::Bool],
                step: Step::Update {
                    guard: Expr::And(vec![boolean(false), Expr::Read(Read::Binding(0))]),
                    writes: vec![],
                },
            },
            Action {
                name: "advance".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: Expr::Not(Box::new(current(1))),
                    writes: vec![(1, boolean(true))],
                },
            },
        ],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(Expr::And(vec![
        equal(current(1), current(1)),
        equal(current(2), current(2)),
    ]));
    let partitions = [OrderedAtomPartition {
        sort: "A",
        classes: &[0, 0],
    }];
    let swaps = [OrderedAtomSwap {
        sort: "A",
        first: 0,
        second: 1,
    }];
    let baseline = |limit| {
        template.study_fixed_projected_ordered_class_bindings(
            &query,
            &partitions,
            &[&swaps],
            &Meter::new(Some(limit)),
            true,
        )
    };
    let cached = |limits, limit| {
        template.study_fixed_projected_ordered_class_indexed_empty_cache(
            &query,
            &partitions,
            &[&swaps],
            &Meter::new(Some(limit)),
            limits,
        )
    };
    let limits = EmptyGroupCacheLimits::default();
    let full = cached(limits, 10_000);
    assert_eq!(
        full.reference.outcome,
        ProjectionOutcome::Checked(Verdict::Holds)
    );
    assert_eq!(
        (
            full.reference.stats.states,
            full.reference.stats.named_edges
        ),
        (2, 1)
    );
    assert_eq!(
        full.reference.binding_counts,
        Some(PrefixCounts {
            candidates: 6,
            rejections: 2
        })
    );
    let plan = BindingStrategyCounts {
        enumerate: 1,
        prefix: 1,
        membership: 2,
    };
    assert_eq!(
        full.reference.binding_execution,
        Some(BindingExecution {
            requested: BindingStrategy::Membership,
            planned_actions: plan,
            started_groups: BindingStrategyCounts {
                enumerate: 2,
                prefix: 1,
                membership: 2
            },
        })
    );
    assert_eq!(
        baseline(10_000).binding_execution,
        Some(BindingExecution {
            requested: BindingStrategy::Membership,
            planned_actions: plan,
            started_groups: BindingStrategyCounts {
                enumerate: 2,
                prefix: 2,
                membership: 4
            },
        })
    );
    let stopped_in_planning = cached(limits, full.reference.analysis_work - 1).reference;
    assert_eq!(
        stopped_in_planning.cutoff,
        Some(model_workbench_core::ProjectionCutoff::Planning)
    );
    assert_eq!(stopped_in_planning.binding_execution, None);
    assert_eq!(
        stopped_in_planning.cache_execution,
        Some(TransitionCacheExecution::not_planned(
            TransitionCacheKind::EmptyGroups
        ))
    );
    let stopped_in_traversal = cached(limits, full.reference.analysis_work).reference;
    assert_eq!(
        stopped_in_traversal.cutoff,
        Some(model_workbench_core::ProjectionCutoff::Traversal)
    );
    assert_eq!(
        stopped_in_traversal.binding_execution,
        Some(BindingExecution {
            requested: BindingStrategy::Membership,
            planned_actions: plan,
            started_groups: BindingStrategyCounts::default(),
        })
    );
    let disabled = cached(EmptyGroupCacheLimits::new(0, 0).unwrap(), 10_000);
    assert_eq!(disabled.cache.unwrap().hits, 0);
    assert_eq!(
        disabled.reference.cache_execution,
        Some(TransitionCacheExecution {
            requested: TransitionCacheKind::EmptyGroups,
            availability: TransitionCacheAvailability::Ready {
                eligible_actions: 4,
                retention_disabled: true
            },
            retention_limited_groups: 0,
        })
    );
    let key_only = cached(EmptyGroupCacheLimits::new(16, 0).unwrap(), 10_000);
    let key_only_stats = key_only.cache.unwrap();
    assert_eq!(
        (
            key_only_stats.hits,
            key_only_stats.retained_keys,
            key_only_stats.retained_ordinals
        ),
        (1, 1, 0)
    );
    assert_eq!(key_only.reference.stats, full.reference.stats);
    assert_eq!(
        key_only.reference.cache_execution,
        Some(TransitionCacheExecution {
            requested: TransitionCacheKind::EmptyGroups,
            availability: TransitionCacheAvailability::Ready {
                eligible_actions: 4,
                retention_disabled: false
            },
            retention_limited_groups: 5,
        })
    );
    let cache = full.cache.unwrap();
    assert_eq!(
        (cache.hits, cache.retained_keys, cache.retained_ordinals),
        (3, 4, 3)
    );
    assert!(cache.charged_work > 0);

    for limit in 0..=full.reference.stats.work + 1 {
        let expected = baseline(limit);
        for limits in [limits, EmptyGroupCacheLimits::new(0, 0).unwrap()] {
            let actual = cached(limits, limit).reference;
            assert_eq!(actual.outcome, expected.outcome, "at {limit}");
            assert_eq!(actual.cutoff, expected.cutoff, "at {limit}");
            assert_eq!(actual.stats, expected.stats, "at {limit}");
            assert_eq!(actual.analysis_work, expected.analysis_work, "at {limit}");
            assert_eq!(actual.replay_work, expected.replay_work, "at {limit}");
            assert_eq!(actual.binding_counts, expected.binding_counts, "at {limit}");
        }
    }
}

#[test]
fn installing_a_candidate_invalidates_the_cached_empty_index() {
    let queue = Sort::Seq(Box::new(Sort::Record(vec![Sort::Bool; 2])), 1);
    let empty = Expr::Literal(queue.clone(), Value::Seq(vec![]));
    let populated = Expr::Literal(
        queue.clone(),
        Value::Seq(vec![Value::Record(vec![
            Value::Bool(false),
            Value::Bool(true),
        ])]),
    );
    let safe = Expr::Not(Box::new(current(1)));
    let template = Template {
        constants: vec![],
        variables: vec![
            queue,
            Sort::Bool,
            Sort::Atom {
                name: "A".into(),
                size: 2,
            },
        ],
        facts: vec![],
        init: Expr::And(vec![equal(current(0), empty.clone()), safe.clone()]),
        actions: vec![
            Action {
                name: "select".into(),
                parameters: vec![Sort::Bool],
                step: Step::Update {
                    guard: contains(true),
                    writes: vec![(1, boolean(true))],
                },
            },
            Action {
                name: "install".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: equal(current(0), empty),
                    writes: vec![(0, populated)],
                },
            },
        ],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(Expr::And(vec![safe, equal(current(2), current(2))]));
    let partitions = [OrderedAtomPartition {
        sort: "A",
        classes: &[0, 0],
    }];
    let swaps = [OrderedAtomSwap {
        sort: "A",
        first: 0,
        second: 1,
    }];
    let measured = |limit| {
        template.study_fixed_projected_ordered_class_indexed_empty_cache(
            &query,
            &partitions,
            &[&swaps],
            &Meter::new(Some(limit)),
            EmptyGroupCacheLimits::default(),
        )
    };
    let full = measured(10_000);
    let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &full.reference.outcome else {
        panic!("missing replayed violation: {full:?}");
    };
    assert_eq!(witness.edges.len(), 2);
    let baseline = template.study_fixed_projected_ordered_class_bindings(
        &query,
        &partitions,
        &[&swaps],
        &Meter::new(Some(10_000)),
        true,
    );
    assert_eq!(baseline.outcome, full.reference.outcome);
    assert_eq!(full.reference.stats, baseline.stats);
    assert_eq!(full.cache.unwrap().retained_keys, 1);
    assert!(full.reference.replay_work > 0);
    let stopped = measured(full.reference.stats.work - 1);
    assert_eq!(
        stopped.reference.cutoff,
        Some(model_workbench_core::ProjectionCutoff::Replay)
    );
    assert_eq!(
        stopped.reference.outcome,
        ProjectionOutcome::Checked(Verdict::Cutoff)
    );
}

#[test]
fn cache_analysis_limit_visibly_falls_back_without_spending_search_work() {
    let template = Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: boolean(true),
        actions: vec![Action {
            name: "unreachable".into(),
            parameters: vec![],
            step: Step::Update {
                guard: Expr::And(vec![boolean(false), Expr::And(vec![boolean(true); 65_536])]),
                writes: vec![],
            },
        }],
    }
    .check()
    .unwrap();
    let query = Query::Invariant(boolean(true));
    let normal = template.study_fixed_safety_projection(&query, 1_000_000);
    assert_eq!(normal.outcome, ProjectionOutcome::Checked(Verdict::Holds));
    assert_eq!(normal.cache_execution, None);

    let cached = template.study_fixed_safety_projection_empty_cache(&query, 1_000_000);
    assert_eq!(cached.reference.outcome, normal.outcome);
    assert_eq!(cached.reference.stats, normal.stats);
    assert_eq!(cached.reference.analysis_work, normal.analysis_work);
    assert!(cached.cache.is_none());
    assert_eq!(
        cached.reference.cache_execution,
        Some(TransitionCacheExecution {
            requested: TransitionCacheKind::EmptyGroups,
            availability: TransitionCacheAvailability::AnalysisLimit,
            retention_limited_groups: 0,
        })
    );
}
