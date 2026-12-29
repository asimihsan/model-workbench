use super::*;

type Record = (bool, bool, bool);

fn fixture(records: &[Record], tag: bool) -> CheckedTemplate {
    let queue = Sort::Seq(Box::new(Sort::Record(vec![Sort::Bool; 3])), 3);
    let mut actions = ["deliver", "deliverAgain"]
        .into_iter()
        .map(|name| Action {
            name: name.into(),
            parameters: vec![Sort::Bool; 2],
            step: Step::Update {
                guard: pair_guard(tag),
                writes: vec![(2, boolean(true))],
            },
        })
        .collect::<Vec<_>>();
    actions.extend([
        Action {
            name: "discard".into(),
            parameters: vec![Sort::Bool; 2],
            step: Step::Update {
                guard: Expr::And(vec![pair_guard(tag), boolean(false)]),
                writes: vec![(2, boolean(false))],
            },
        },
        Action {
            name: "tick".into(),
            parameters: vec![],
            step: Step::Update {
                guard: boolean(true),
                writes: vec![(2, no(current(2)))],
            },
        },
    ]);
    Template {
        constants: vec![],
        variables: vec![
            queue.clone(),
            Sort::Atom {
                name: "Observer".into(),
                size: 2,
            },
            Sort::Bool,
        ],
        facts: vec![],
        init: Expr::And(vec![
            eq(current(0), Expr::Literal(queue, state(records).remove(0))),
            no(current(2)),
        ]),
        actions,
    }
    .check()
    .unwrap()
}

fn assert_same_accounting(reference: &ProjectionReport, candidate: &ProjectionReport) {
    assert_eq!(candidate.outcome, reference.outcome);
    assert_eq!(candidate.cutoff, reference.cutoff);
    assert_eq!(candidate.stats, reference.stats);
    assert_eq!(candidate.analysis_work, reference.analysis_work);
    assert_eq!(candidate.replay_work, reference.replay_work);
    assert_eq!(candidate.binding_counts, reference.binding_counts);
}

fn assert_work_boundary(full: &ProjectionReport, limited: &ProjectionReport, budget: u64) {
    if budget < full.stats.work {
        assert_eq!(limited.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
    } else {
        assert_same_accounting(full, limited);
    }
}

fn check_composition(records: &[Record], tag: bool, budget_sample: u16) {
    let template = fixture(records, tag);
    let eligible = records
        .iter()
        .filter_map(|&(a, b, t)| (t == tag).then_some((a, b)))
        .collect::<BTreeSet<_>>();
    let partitions = [OrderedAtomPartition {
        sort: "Observer",
        classes: &[0, 0],
    }];
    let swap = [OrderedAtomSwap {
        sort: "Observer",
        first: 0,
        second: 1,
    }];
    let lifts: &[&[OrderedAtomSwap<'_>]] = &[&swap];

    for safe in [false, true] {
        let predicate = if safe {
            eq(current(2), current(2))
        } else {
            no(current(2))
        };
        let query = Query::Invariant(Expr::And(vec![eq(current(1), current(1)), predicate]));
        let ordinary = |limit| {
            template.study_fixed_projected_ordered_classes(
                &query,
                &partitions,
                lifts,
                &Meter::new(limit),
            )
        };
        let bind = |index, limit| {
            template.study_fixed_projected_ordered_class_bindings(
                &query,
                &partitions,
                lifts,
                &Meter::new(limit),
                index,
            )
        };
        let base = ordinary(None);
        let indexed = bind(true, None);
        let prefix = bind(false, None);
        assert_eq!(
            (&indexed.outcome, &prefix.outcome),
            (&base.outcome, &base.outcome)
        );
        let matching = eligible.len() as u64;
        let empty_hits = if matching == 0 { 3 } else { 1 };
        let delta_hits = if matching == 0 { 0 } else { 2 };
        if safe {
            assert_eq!(base.outcome, ProjectionOutcome::Checked(Verdict::Holds));
            assert_eq!(prefix.binding_counts.unwrap().candidates, 26);
            assert_eq!(
                indexed.binding_counts.unwrap().candidates,
                2 * (3 * matching + 1)
            );
            // Both flag values are reachable by ticking. For each source,
            // the two delivery labels share the same destination and each
            // matching pair still contributes one edge to each label.
            let edges = 2 * (2 * matching + 1);
            for report in [&base, &prefix, &indexed] {
                assert_eq!((report.stats.states, report.stats.named_edges), (2, edges));
            }
        } else {
            let ProjectionOutcome::Checked(Verdict::Violation(witness)) = &base.outcome else {
                panic!("missing one-step failure for {records:?}, tag={tag}");
            };
            assert_eq!(witness.edges.len(), 1);
            let edge = &witness.edges[0];
            if let Some(&(a, b)) = eligible.first() {
                assert_eq!(edge.name.as_ref(), "deliver");
                assert_eq!(edge.bindings, [Value::Bool(a), Value::Bool(b)]);
            } else {
                assert_eq!(edge.name.as_ref(), "tick");
                assert!(edge.bindings.is_empty());
            }
        }

        for budget in [prefix.stats.work - 1, prefix.stats.work] {
            assert_work_boundary(&prefix, &bind(false, Some(budget)), budget);
        }
        for budget in [
            0,
            u64::from(budget_sample) % (base.stats.work + 1),
            base.stats.work - 1,
            base.stats.work,
        ] {
            let reference = ordinary(Some(budget));
            assert_work_boundary(&base, &reference, budget);
            let reuse = template.study_fixed_projected_ordered_class_reuse(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(budget)),
            );
            let empty = template.study_fixed_projected_ordered_class_empty_cache(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(budget)),
            );
            let delta = template.study_fixed_projected_ordered_class_delta_cache(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(budget)),
            );
            for report in [&reuse.reference, &empty.reference, &delta.reference] {
                assert_same_accounting(&reference, report);
            }
            if safe && budget == base.stats.work {
                assert_eq!(empty.cache.unwrap().hits, empty_hits);
                assert_eq!(delta.cache.unwrap().hits, delta_hits);
            }
        }

        for budget in [
            0,
            u64::from(budget_sample) % (indexed.stats.work + 1),
            indexed.stats.work - 1,
            indexed.stats.work,
        ] {
            let reference = bind(true, Some(budget));
            assert_work_boundary(&indexed, &reference, budget);
            let cached = template.study_fixed_projected_ordered_class_indexed_empty_cache(
                &query,
                &partitions,
                lifts,
                &Meter::new(Some(budget)),
                EmptyGroupCacheLimits::default(),
            );
            assert_same_accounting(&reference, &cached.reference);
            if safe && budget == indexed.stats.work {
                assert_eq!(cached.cache.unwrap().hits, empty_hits);
            }
        }
    }
}

#[test]
fn binding_and_cache_strategies_agree_with_the_small_graph() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    let config = Config::with_source_file(file!());
    let mut runner = TestRunner::new(Config {
        cases: config.cases.min(48),
        test_name: Some(concat!(
            module_path!(),
            "::binding_and_cache_strategies_agree_with_the_small_graph"
        )),
        ..config
    });
    runner
        .run(
            &(
                prop::collection::vec(any::<Record>(), 0..=3),
                any::<bool>(),
                any::<u16>(),
            ),
            |(records, tag, budget_sample)| {
                check_composition(&records, tag, budget_sample);
                Ok(())
            },
        )
        .unwrap();
}
