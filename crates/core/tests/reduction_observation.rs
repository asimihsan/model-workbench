// SPDX-License-Identifier: MPL-2.0
#![cfg(feature = "behavioral-reduction-study")]

use model_workbench_core::{
    Action, CheckedTemplate, EmptyGroupCacheLimits, Expr, Meter, OrderedAtomPartition,
    OrderedAtomSwap, ProjectionCutoff, ProjectionOutcome, ProjectionReport, Query, Read,
    ReductionDecline, ReductionPlan, ReductionPlanOutcome, Sort, Step, Template, Value, Verdict,
};

const LIMIT: u64 = 100_000;

fn truth() -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(true))
}

fn template() -> Template {
    Template {
        constants: vec![],
        variables: vec![Sort::Atom {
            name: "Peer".into(),
            size: 2,
        }],
        facts: vec![truth()],
        init: truth(),
        actions: vec![Action {
            name: "idle".into(),
            parameters: vec![],
            step: Step::Update {
                guard: truth(),
                writes: vec![],
            },
        }],
    }
}

fn property() -> Expr {
    let peer = Expr::Read(Read::Current(0));
    Expr::Eq(Box::new(peer.clone()), Box::new(peer))
}

fn classes(template: &CheckedTemplate, query: &Query, meter: &Meter) -> ProjectionReport {
    template.study_fixed_projected_ordered_classes(
        query,
        &[OrderedAtomPartition {
            sort: "Peer",
            classes: &[0, 0],
        }],
        &[&[OrderedAtomSwap {
            sort: "Peer",
            first: 0,
            second: 1,
        }]],
        meter,
    )
}

fn inspect_classes(template: &CheckedTemplate, query: &Query, limit: u64) -> ReductionPlan {
    template.inspect_fixed_projected_ordered_classes(
        query,
        &[OrderedAtomPartition {
            sort: "Peer",
            classes: &[0, 0],
        }],
        &[&[OrderedAtomSwap {
            sort: "Peer",
            first: 0,
            second: 1,
        }]],
        &Meter::new(Some(limit)),
    )
}

#[test]
fn explain_respects_both_planning_boundaries() {
    let template = template().check().unwrap();
    let query = Query::Invariant(property());
    let projection = |limit| template.inspect_fixed_safety_projection(&query, limit);
    let classes = |limit| inspect_classes(&template, &query, limit);
    for inspector in [&projection as &dyn Fn(u64) -> ReductionPlan, &classes] {
        let ready = inspector(LIMIT);
        assert_eq!(
            ready.outcome,
            ReductionPlanOutcome::Ready {
                retained_slots: vec![0]
            }
        );
        assert_eq!(inspector(ready.work), ready);
        assert_eq!(
            inspector(ready.work - 1).outcome,
            ReductionPlanOutcome::Cutoff(ProjectionCutoff::Planning)
        );
    }
}

#[test]
fn relation_is_explained_as_an_unsupported_transition_form() {
    let mut input = template();
    input.actions[0].step = Step::Relation(truth());
    let model = input.check().unwrap();
    let query = Query::Invariant(property());
    for inspected in [
        model.inspect_fixed_safety_projection(&query, LIMIT),
        inspect_classes(&model, &query, LIMIT),
    ] {
        assert_eq!(
            inspected.outcome,
            ReductionPlanOutcome::Declined(ReductionDecline::TransitionForm)
        );
    }
}

#[test]
fn plain_projection_and_classes_respect_every_budget_boundary() {
    let template = template().check().unwrap();
    let query = Query::Invariant(property());
    let ordinary = template.run(&query, &Meter::new(Some(LIMIT)));
    assert_eq!(ordinary.verdict, Verdict::Holds);
    assert_eq!((ordinary.stats.states, ordinary.stats.named_edges), (2, 2));

    let project = |limit| template.study_fixed_safety_projection(&query, limit);
    let quotient = |limit| classes(&template, &query, &Meter::new(Some(limit)));
    // Both feature combinations preserve the study-only work accounting.
    for (run, counts, exact) in [
        (&project as &dyn Fn(u64) -> _, (2, 2), 56),
        (&quotient, (1, 1), 83),
    ] {
        let complete = run(LIMIT);
        assert_eq!(complete.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert_eq!((complete.stats.states, complete.stats.named_edges), counts);
        assert_eq!(complete.stats.work, exact);
        for limit in 0..exact {
            let report = run(limit);
            assert_eq!(report.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
            assert!(report.stats.work <= limit);
        }
        for limit in [exact, exact + 1] {
            let report = run(limit);
            assert_eq!(report.outcome, complete.outcome);
            assert_eq!(report.stats, complete.stats);
        }
    }
}

#[test]
fn internal_dependency_cap_is_distinct_from_the_callers_work_limit() {
    let template = template().check().unwrap();
    let query = Query::Invariant(Expr::And(vec![truth(); 65_536]));
    let project = |limit| template.study_fixed_safety_projection(&query, limit);
    let quotient = |limit| classes(&template, &query, &Meter::new(Some(limit)));

    let raised =
        |cap| template.inspect_fixed_safety_projection_with_analysis_limit(&query, 1_000_000, cap);
    assert_eq!(
        raised(65_536).outcome,
        ReductionPlanOutcome::Cutoff(ProjectionCutoff::DependencyAnalysis)
    );
    let ready = raised(131_072);
    assert_eq!(
        ready.outcome,
        ReductionPlanOutcome::Ready {
            retained_slots: vec![]
        }
    );
    assert_eq!(ready, raised(u64::MAX));
    assert_eq!(
        raised(0).outcome,
        ReductionPlanOutcome::Cutoff(ProjectionCutoff::DependencyAnalysis)
    );

    for run in [&project as &dyn Fn(u64) -> _, &quotient] {
        let capped = run(1_000_000);
        assert_eq!(capped.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
        assert_eq!(capped.cutoff, Some(ProjectionCutoff::DependencyAnalysis));
        assert_eq!(capped.stats.states, 0);
        assert_eq!(capped.replay_work, 0);
        assert!(capped.stats.work < 1_000_000);

        // When both ceilings are reached together, report the user's budget.
        for limit in [capped.stats.work - 1, capped.stats.work] {
            let limited = run(limit);
            assert_eq!(limited.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
            assert_eq!(limited.cutoff, Some(ProjectionCutoff::Planning));
            assert_eq!(limited.stats.work, limit);
        }
        let beyond = run(capped.stats.work + 1);
        assert_eq!(beyond.cutoff, capped.cutoff);
        assert_eq!(beyond.stats, capped.stats);
    }
}

#[test]
#[cfg(not(feature = "branch-observation-study"))]
fn coupled_certificate_keeps_dependency_analysis_limit_distinct() {
    let mut input = template();
    // Small guards keep each equivariance check within its own limit.
    // Together the actions exceed the global dependency analysis allowance.
    let idle = input.actions.pop().unwrap();
    input.actions = (0..24_000)
        .map(|index| Action {
            name: format!("idle_{index}").into(),
            ..idle.clone()
        })
        .collect();
    let template = input.check().unwrap();
    let query = Query::Invariant(property());
    let swap = [OrderedAtomSwap {
        sort: "Peer",
        first: 0,
        second: 1,
    }];
    let run = |limit| {
        template.study_fixed_projected_coupled_safety(&query, &swap, &Meter::new(Some(limit)))
    };
    let capped = run(2_000_000);
    assert_eq!(capped.outcome, ProjectionOutcome::Checked(Verdict::Cutoff));
    assert_eq!(capped.cutoff, Some(ProjectionCutoff::DependencyAnalysis));
    assert_eq!(capped.stats.states, 0);
    assert_eq!(
        run(capped.stats.work).cutoff,
        Some(ProjectionCutoff::Planning)
    );
}

#[test]
fn empty_cache_under_smaller_retention_caps_preserves_exact_search() {
    let mut input = template();
    input.variables.push(Sort::Bool);
    let flag = Expr::Read(Read::Current(1));
    input.actions = vec![
        Action {
            name: "disabled".into(),
            parameters: vec![],
            step: Step::Update {
                guard: Expr::Not(Box::new(truth())),
                writes: vec![],
            },
        },
        Action {
            name: "beforeFlag".into(),
            parameters: vec![],
            step: Step::Update {
                guard: Expr::Not(Box::new(flag.clone())),
                writes: vec![],
            },
        },
    ];
    let template = input.check().unwrap();
    let query = Query::Invariant(Expr::And(vec![
        property(),
        Expr::Or(vec![flag.clone(), Expr::Not(Box::new(flag))]),
    ]));
    let partitions = [OrderedAtomPartition {
        sort: "Peer",
        classes: &[0, 0],
    }];
    let swap = [OrderedAtomSwap {
        sort: "Peer",
        first: 0,
        second: 1,
    }];
    let expected = classes(&template, &query, &Meter::new(Some(LIMIT)));
    assert_eq!(expected.outcome, ProjectionOutcome::Checked(Verdict::Holds));
    assert_eq!((expected.stats.states, expected.stats.named_edges), (2, 1));

    for (keys, ordinals, counts) in [
        (0, 0, (0, 0, 0)),
        (1, 1, (1, 1, 0)),
        (2, 0, (1, 1, 0)),
        (2, 1, (1, 2, 1)),
    ] {
        let caps = EmptyGroupCacheLimits::new(keys, ordinals).unwrap();
        for budget in 0..=expected.stats.work + 1 {
            let reference = classes(&template, &query, &Meter::new(Some(budget)));
            let studied = template.study_fixed_projected_ordered_class_empty_cache_with_limits(
                &query,
                &partitions,
                &[&swap],
                &Meter::new(Some(budget)),
                caps,
            );
            assert_eq!(studied.reference.outcome, reference.outcome);
            assert_eq!(studied.reference.stats, reference.stats);
            assert_eq!(studied.reference.cutoff, reference.cutoff);
            assert_eq!(studied.reference.analysis_work, reference.analysis_work);
            assert_eq!(studied.reference.replay_work, reference.replay_work);
            if budget == expected.stats.work {
                let cache = studied.cache.unwrap();
                assert_eq!(
                    (cache.hits, cache.retained_keys, cache.retained_ordinals),
                    counts
                );
            }
        }
    }
    assert!(EmptyGroupCacheLimits::new(usize::MAX, 0).is_none());
    assert!(EmptyGroupCacheLimits::new(0, usize::MAX).is_none());
}

#[cfg(feature = "branch-observation-study")]
mod observed {
    use super::*;
    use std::sync::Arc;

    fn recorded(expr: Expr) -> Expr {
        // The marker lives inside a helper body, where top-level scans miss it.
        Expr::Call(vec![], Arc::new(Expr::ObserveBranch(0, 0, Box::new(expr))))
    }

    fn declines(template: &CheckedTemplate, query: &Query) {
        for inspected in [
            template.inspect_fixed_safety_projection(query, LIMIT),
            inspect_classes(template, query, LIMIT),
        ] {
            assert_eq!(
                inspected.outcome,
                ReductionPlanOutcome::Declined(ReductionDecline::ObservationMode)
            );
        }
        for report in [
            template.study_fixed_safety_projection(query, LIMIT),
            classes(template, query, &Meter::new(Some(LIMIT))),
        ] {
            assert_eq!(report.outcome, ProjectionOutcome::Unsupported);
            assert_eq!(report.stats.states, 0);
            assert_eq!(report.stats.named_edges, 0);
        }
    }

    #[test]
    fn observed_facts_initialization_actions_and_queries_keep_ordinary_evidence() {
        for position in 0..6 {
            let mut input = template();
            let mut predicate = property();
            match position {
                0 => input.facts[0] = recorded(truth()),
                1 => input.init = recorded(truth()),
                2 => {
                    let Step::Update { guard, .. } = &mut input.actions[0].step else {
                        unreachable!();
                    };
                    *guard = recorded(truth());
                }
                3 => {
                    let Step::Update { writes, .. } = &mut input.actions[0].step else {
                        unreachable!();
                    };
                    writes.push((0, recorded(Expr::Read(Read::Current(0)))));
                }
                4 => predicate = recorded(predicate),
                5 => predicate = Expr::ObserveCondition(0, Box::new(predicate)),
                _ => unreachable!(),
            }
            let query = Query::Invariant(predicate);
            let template = input.check().unwrap();
            declines(&template, &query);

            // Site zero can record on a fresh meter without a site list.
            let meter = Meter::new(Some(LIMIT)).with_action_activity(1);
            let ordinary = template.run(&query, &meter);
            assert_eq!(ordinary.verdict, Verdict::Holds);
            assert_eq!(
                meter.observed_branches(0),
                if position == 5 { 2 } else { 1 }
            );
            assert_eq!(meter.action_activity().next().unwrap().named, 2);
        }
    }

    #[test]
    fn observed_queries_are_declined_before_typing_the_marked_expression() {
        let template = template().check().unwrap();
        let mut hidden = Expr::Read(Read::Current(99));
        for _ in 0..64 {
            hidden = Expr::ObserveCondition(0, Box::new(hidden));
        }
        let top = Query::Invariant(hidden.clone());
        for report in [
            template.study_fixed_safety_projection(&top, 0),
            classes(&template, &top, &Meter::new(Some(0))),
        ] {
            assert_eq!(report.outcome, ProjectionOutcome::Unsupported);
            assert_eq!(report.stats.work, 0);
        }
        declines(
            &template,
            &Query::Invariant(Expr::And(vec![truth(), hidden])),
        );
    }

    #[test]
    fn configured_observers_cannot_run_over_class_representatives() {
        let template = template().check().unwrap();
        let query = Query::Invariant(property());
        for meter in [
            Meter::new(Some(LIMIT)).with_branch_sites(1),
            Meter::new(Some(LIMIT)).with_action_activity(1),
        ] {
            let report = classes(&template, &query, &meter);
            assert_eq!(report.outcome, ProjectionOutcome::Unsupported);
            assert_eq!(meter.work(), 0);
            assert_eq!(meter.observed_branches(0), 0);
            assert!(meter.action_activity().all(|activity| activity.named == 0));
        }
    }
}

#[test]
fn unsupported_projection_preserves_the_selection_prefix() {
    let model = template().check().unwrap();
    let meter = Meter::new(Some(LIMIT));
    meter.charge().unwrap();
    for query in [
        Query::Reachable(property()),
        #[cfg(feature = "branch-observation-study")]
        Query::Invariant(Expr::ObserveCondition(0, Box::new(property()))),
    ] {
        let report = model
            .study_distinct_safety_projection(&query, &meter)
            .unwrap();
        assert_eq!(report.outcome, ProjectionOutcome::Unsupported);
        assert_eq!(report.stats.work, 1);
        assert_eq!(report.stats.work, meter.work());
        assert_eq!(report.stats.states, 0);
    }
}
