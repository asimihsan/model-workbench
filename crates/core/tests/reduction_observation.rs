// SPDX-License-Identifier: MPL-2.0
#![cfg(feature = "behavioral-reduction-study")]

use model_workbench_core::{
    Action, CheckedTemplate, Expr, Meter, OrderedAtomPartition, OrderedAtomSwap, ProjectionOutcome,
    ProjectionReport, Query, Read, Sort, Step, Template, Value, Verdict,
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

#[cfg(feature = "branch-observation-study")]
mod observed {
    use super::*;
    use std::sync::Arc;

    fn recorded(expr: Expr) -> Expr {
        // The marker lives inside a helper body, where top-level scans miss it.
        Expr::Call(vec![], Arc::new(Expr::ObserveBranch(0, 0, Box::new(expr))))
    }

    fn declines(template: &CheckedTemplate, query: &Query) {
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
