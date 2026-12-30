use super::*;
use crate::{Action, Read, Step, Template};
use proptest::prelude::*;

const TERMINAL: usize = 3;

fn atom() -> Sort {
    Sort::Atom {
        name: "Node".into(),
        size: 4,
    }
}

fn node(index: usize) -> Expr {
    Expr::Literal(atom(), Value::Atom("Node".into(), index))
}

fn at(index: usize) -> Expr {
    Expr::Eq(
        Box::new(Expr::Read(Read::Current(0))),
        Box::new(node(index)),
    )
}

fn in_mask(mask: u8) -> Expr {
    Expr::Or(
        (0..4)
            .filter(|&index| mask & (1 << index) != 0)
            .map(at)
            .collect(),
    )
}

fn by_identity(masks: [u8; 2]) -> Expr {
    Expr::If(
        Box::new(Expr::Read(Read::Binding(0))),
        Box::new(in_mask(masks[1])),
        Box::new(in_mask(masks[0])),
    )
}

fn model(edges: &[(usize, usize)]) -> CheckedTemplate {
    let mut actions = vec![Action {
        name: "drain".into(),
        parameters: vec![],
        step: Step::Update {
            guard: Expr::Not(Box::new(at(TERMINAL))),
            writes: vec![(0, node(TERMINAL))],
        },
    }];
    for (index, &(source, target)) in edges.iter().enumerate() {
        actions.push(Action {
            name: format!("e{index}").into(),
            parameters: vec![],
            step: Step::Update {
                guard: at(source),
                writes: vec![(0, node(target))],
            },
        });
    }
    Template {
        constants: vec![],
        variables: vec![atom()],
        facts: vec![],
        init: at(0),
        actions,
    }
    .check()
    .unwrap()
}

/// Interpret the two-state obligation monitor explicitly over reachable
/// pairs of an application state and whether this obligation is outstanding.
fn reference(
    edges: &[(usize, usize)],
    triggers: [u8; 2],
    responses: [u8; 2],
) -> Vec<PendingActionCount> {
    let links: Vec<_> = (0..TERMINAL)
        .map(|source| (0, source, TERMINAL))
        .chain(
            edges
                .iter()
                .enumerate()
                .map(|(id, &(source, target))| (id + 1, source, target)),
        )
        .collect();
    let mut counts = vec![PendingActionCount::default(); edges.len() + 1];
    for (trigger, response) in triggers.into_iter().zip(responses) {
        let p = |state: usize| trigger & (1 << state) != 0;
        let q = |state: usize| response & (1 << state) != 0;
        let mut todo = vec![(0, p(0) && !q(0))];
        let mut seen = [[false; 2]; 4];
        while let Some((state, pending)) = todo.pop() {
            if std::mem::replace(&mut seen[state][usize::from(pending)], true) {
                continue;
            }
            for &(action, source, target) in &links {
                if source == state {
                    if pending {
                        counts[action].named += 1;
                        counts[action].discharging += u64::from(q(target));
                    }
                    todo.push((target, (pending || p(target)) && !q(target)));
                }
            }
        }
    }
    counts
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn pending_action_counts_match_grounded_history_automata(
        edges in prop::collection::vec((0usize..4, 0usize..4), 0..=10),
        p in any::<[u8; 2]>(),
        q in any::<[u8; 2]>(),
        high_budget in 0u64..3_000,
    ) {
        let model = model(&edges);
        // Drain is continuously enabled in any run that never reaches the
        // terminal response state. Both grounded responses must hold.
        let responses = q.map(|mask| mask | (1 << TERMINAL));
        let query = TemporalQuery {
            responses: vec![Response {
                binders: vec![Sort::Bool],
                trigger: by_identity(p),
                response: by_identity(responses),
            }],
            fairness: vec![Fairness {
                kind: FairnessKind::Weak,
                binders: vec![],
                action: 0,
                arguments: vec![],
            }],
        };
        let expected = reference(&edges, p, responses);
        let (report, coverage, _, pending) = model.run_temporal_with_quality_coverage(
            &query, None, &Meter::new(None),
        );
        prop_assert_eq!(report.verdict, TemporalVerdict::Holds);
        prop_assert!(coverage.exhaustive);
        prop_assert_eq!(pending.0.unwrap(), vec![expected]);
        for cap in [0, high_budget, report.stats.work - 1, report.stats.work] {
            let (ordinary, phase) =
                model.run_temporal_with_progress(&query, None, &Meter::new(Some(cap)));
            let observed = model.run_temporal_with_quality_progress(
                &query, None, &Meter::new(Some(cap)),
            );
            prop_assert_eq!(observed.report.verdict, ordinary.verdict);
            prop_assert_eq!(observed.report.stats, ordinary.stats);
            prop_assert_eq!(observed.report.instances, ordinary.instances);
            prop_assert_eq!(observed.cutoff_phase, phase);
        }
    }
}

#[test]
fn table_boundary_does_not_change_the_check_at_zero_work() {
    let model = model(&[]);
    let response = Response {
        binders: vec![],
        trigger: at(0),
        response: at(TERMINAL),
    };
    for (clauses, available) in [(4096, true), (4097, false)] {
        let query = TemporalQuery {
            responses: vec![response.clone(); clauses],
            fairness: vec![],
        };
        let (observed, scans, _, actions) =
            model.run_temporal_with_quality_coverage(&query, None, &Meter::new(Some(0)));
        let ordinary = model.run_temporal(&query, &Meter::new(Some(0)));
        assert_eq!(observed.verdict, ordinary.verdict);
        assert_eq!(observed.stats, ordinary.stats);
        assert!(!scans.exhaustive);
        assert_eq!(actions.0.is_some(), available);
        if let Some(rows) = actions.0 {
            assert_eq!(rows.len(), clauses);
            assert!(
                rows.iter()
                    .all(|row| row == &[PendingActionCount::default()])
            );
        }
    }
}

#[test]
fn a_cutoff_can_preserve_positive_pending_action_evidence() {
    let model = model(&[(0, 1), (1, 0), (1, 1)]);
    let query = TemporalQuery {
        responses: vec![Response {
            binders: vec![],
            trigger: at(0),
            response: at(TERMINAL),
        }],
        fairness: vec![Fairness {
            kind: FairnessKind::Weak,
            binders: vec![],
            action: 0,
            arguments: vec![],
        }],
    };
    let (full, coverage, _, actions) =
        model.run_temporal_with_quality_coverage(&query, None, &Meter::new(None));
    assert!(coverage.exhaustive);
    let complete = actions.0.unwrap();
    let (_, partial, _, actions) = (0..full.stats.work)
        .map(|cap| model.run_temporal_with_quality_coverage(&query, None, &Meter::new(Some(cap))))
        .find(|(report, _, _, actions)| {
            report.verdict == TemporalVerdict::Cutoff && actions.0.as_ref().unwrap()[0][0].named > 0
        })
        .expect("a charged cutoff after observing a named discharge");
    assert!(!partial.exhaustive);
    let partial = actions.0.unwrap();
    assert!(partial[0][0].discharging > 0);
    assert!(partial[0].iter().zip(&complete[0]).all(|(prefix, all)| {
        prefix.named <= all.named && prefix.discharging <= all.discharging
    }));
}
