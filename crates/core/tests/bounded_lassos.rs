use std::{collections::BTreeSet, ops::ControlFlow};

use model_workbench_core::{
    Action, BoundedLassoError, BoundedLassoLimits, Expr, Fairness, FairnessKind, Meter, Read,
    ReplayError, Response, Sort, Step, Template, TemporalQuery, TemporalStep, Value,
};

const LIMITS: BoundedLassoLimits = BoundedLassoLimits {
    prefix_steps: 2,
    loop_steps: 2,
    path_values: 8,
};

fn model() -> model_workbench_core::CheckedTemplate {
    Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: at(false),
        actions: [false, true]
            .into_iter()
            .map(|source| Action {
                name: if source { "back" } else { "go" }.into(),
                parameters: vec![],
                step: Step::Update {
                    guard: at(source),
                    writes: vec![(0, Expr::Literal(Sort::Bool, Value::Bool(!source)))],
                },
            })
            .collect(),
    }
    .check()
    .unwrap()
}

fn at(value: bool) -> Expr {
    Expr::Eq(
        Box::new(Expr::Read(Read::Current(0))),
        Box::new(Expr::Literal(Sort::Bool, Value::Bool(value))),
    )
}

fn mask(bits: usize) -> Expr {
    Expr::Or(
        (0..2)
            .filter(|index| bits & (1 << index) != 0)
            .map(|index| at(index == 1))
            .collect(),
    )
}

fn query(trigger: usize, response: usize, fairness: Option<FairnessKind>) -> TemporalQuery {
    TemporalQuery {
        responses: vec![Response {
            binders: vec![],
            trigger: mask(trigger),
            response: mask(response),
        }],
        fairness: fairness
            .into_iter()
            .flat_map(|kind| {
                (0..2).map(move |action| Fairness {
                    kind,
                    binders: vec![],
                    action,
                    arguments: vec![],
                })
            })
            .collect(),
    }
}

type Candidate = (Vec<usize>, usize, usize);

fn reference(
    trigger: usize,
    response: usize,
    fairness: Option<FairnessKind>,
) -> BTreeSet<Candidate> {
    let mut result = BTreeSet::new();
    for length in 1..=4 {
        for mut number in 0usize..3usize.pow(length) {
            let mut calls = Vec::new();
            let mut states = vec![0];
            for _ in 0..length {
                let current = *states.last().unwrap();
                let call = number % 3;
                number /= 3;
                if call == 2 {
                    states.push(current);
                } else if call == current {
                    states.push(1 - current);
                } else {
                    break;
                }
                calls.push(call);
            }
            if calls.len() != length as usize {
                continue;
            }
            for start in 0..calls.len().min(3) {
                if calls.len() - start > 2 || states[start] != *states.last().unwrap() {
                    continue;
                }
                let positions = &states[start..calls.len()];
                let fair = fairness.is_none_or(|kind| {
                    (0..2).all(|action| {
                        calls[start..].contains(&action)
                            || match kind {
                                FairnessKind::Weak => {
                                    positions.iter().any(|&state| state != action)
                                }
                                FairnessKind::Strong => {
                                    positions.iter().all(|&state| state != action)
                                }
                            }
                    })
                });
                if !fair {
                    continue;
                }
                for occurrence in 0..=start {
                    if trigger & (1 << states[occurrence]) != 0
                        && states[occurrence..]
                            .iter()
                            .all(|state| response & (1 << state) == 0)
                    {
                        result.insert((calls.clone(), start, occurrence));
                    }
                }
            }
        }
    }
    result
}

#[test]
fn bounded_candidates_equal_independent_walk_enumeration() {
    let model = model();
    for trigger in 0..4 {
        for response in 0..4 {
            for fairness in [None, Some(FairnessKind::Weak), Some(FairnessKind::Strong)] {
                let mut actual = BTreeSet::new();
                let mut last = 0;
                let complete = model
                    .visit_bounded_lassos(
                        &query(trigger, response, fairness),
                        &[],
                        LIMITS,
                        &Meter::new(None),
                        |start, steps| {
                            assert!(steps.len() >= last);
                            last = steps.len();
                            let names = steps
                                .iter()
                                .map(|step| match step {
                                    TemporalStep::Named(edge) => edge.action,
                                    TemporalStep::Stutter(_) => 2,
                                })
                                .collect();
                            assert!(actual.insert((names, start.loop_start, start.trigger)));
                            ControlFlow::<()>::Continue(())
                        },
                    )
                    .unwrap();
                assert!(complete.is_continue());
                assert_eq!(actual, reference(trigger, response, fairness));
            }
        }
    }
}

#[test]
fn retention_and_exact_work_exhaustion_are_distinct() {
    let model = model();
    let query = query(1, 0, Some(FairnessKind::Weak));
    let run = |meter: &Meter, limits| {
        model.visit_bounded_lassos(&query, &[], limits, meter, |_, _| {
            ControlFlow::<()>::Continue(())
        })
    };
    let full = Meter::new(None);
    assert!(run(&full, LIMITS).unwrap().is_continue());
    assert!(
        run(&Meter::new(Some(full.work())), LIMITS)
            .unwrap()
            .is_continue()
    );
    assert_eq!(
        run(&Meter::new(Some(full.work() - 1)), LIMITS),
        Err(BoundedLassoError::Replay(ReplayError::Cutoff))
    );
    assert_eq!(
        run(
            &Meter::new(None),
            BoundedLassoLimits {
                path_values: 0,
                ..LIMITS
            }
        ),
        Err(BoundedLassoError::Retention)
    );
}

#[test]
fn grounding_errors_are_reported_even_without_a_trigger() {
    let model = Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: at(false),
        actions: vec![Action {
            name: "set".into(),
            parameters: vec![Sort::Bool],
            step: Step::Update {
                guard: at(false),
                writes: vec![(0, Expr::Read(Read::Binding(0)))],
            },
        }],
    }
    .check()
    .unwrap();
    let mut query = query(0, 0, None);
    query.fairness.push(Fairness {
        kind: FairnessKind::Weak,
        binders: vec![],
        action: 0,
        arguments: vec![Expr::Head(Box::new(Expr::MakeSeq(Sort::Bool, 1, vec![])))],
    });
    let result = model.visit_bounded_lassos(&query, &[], LIMITS, &Meter::new(None), |_, _| {
        ControlFlow::<()>::Continue(())
    });
    assert_eq!(
        result,
        Err(BoundedLassoError::Replay(ReplayError::Evaluation(
            model_workbench_core::Diagnostic::EmptyHead
        )))
    );
}
