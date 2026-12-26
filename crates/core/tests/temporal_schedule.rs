use std::convert::Infallible;

use model_workbench_core::{
    Action, CheckedTemplate, Expr, Fairness, FairnessKind, GroundedUpdate, LassoSchedule,
    LassoStart, Meter, Read, ReplayError, Response, ScheduleFailure, ScheduleOutcome, Sort, State,
    Step, Template, TemporalCall, TemporalQuery, TemporalStep, Value,
};

fn lit(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn not(expression: Expr) -> Expr {
    Expr::Not(Box::new(expression))
}

fn current() -> Expr {
    Expr::Read(Read::Current(0))
}

fn policy() -> Expr {
    Expr::Read(Read::Constant(0))
}

fn model() -> CheckedTemplate {
    Template {
        constants: vec![(Sort::Bool, None)],
        facts: vec![],
        variables: vec![Sort::Bool],
        init: not(current()),
        actions: vec![
            Action {
                name: "flip".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: lit(true),
                    writes: vec![(
                        0,
                        Expr::If(
                            Box::new(policy()),
                            Box::new(not(current())),
                            Box::new(current()),
                        ),
                    )],
                },
            },
            Action {
                name: "advance".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: Expr::And(vec![policy(), not(current())]),
                    writes: vec![(0, lit(true))],
                },
            },
        ],
    }
    .check()
    .unwrap()
}

fn query(trigger: Expr, response: Expr) -> TemporalQuery {
    TemporalQuery {
        responses: vec![Response {
            binders: vec![],
            trigger,
            response,
        }],
        fairness: vec![Fairness {
            kind: FairnessKind::Weak,
            binders: vec![],
            action: 1,
            arguments: vec![],
        }],
    }
}

fn start(initial: &State, calls: usize) -> LassoSchedule<'_> {
    LassoSchedule {
        start: LassoStart {
            initial,
            trigger: 0,
            loop_start: 0,
            response: 0,
            bindings: &[],
        },
        calls,
    }
}

fn named(action: usize) -> TemporalCall {
    TemporalCall::Named(GroundedUpdate {
        action,
        bindings: vec![],
    })
}

#[test]
fn a_closed_loop_reports_changed_obligations_and_enabledness_independently() {
    let model = model();
    let query = query(not(policy()), policy());
    let initial = vec![Value::Bool(false)];
    let schedule = start(&initial, 1);
    for enabled in [false, true] {
        let report = model.project_pinned_lasso(
            &query,
            &[Value::Bool(enabled)],
            schedule,
            |_| Ok::<_, Infallible>(TemporalCall::Stutter),
            &Meter::new(None),
            |_, _| Ok(()),
        );
        assert_eq!(report.result, Ok(()));
        let observations = report.observations;
        assert_eq!(observations.path, Some(ScheduleOutcome::Completed));
        assert_eq!(observations.loop_closed, Some(true));
        assert_eq!(observations.trigger, Some(!enabled));
        assert_eq!(observations.first_response, enabled.then_some(0));
        let fairness = observations.fairness.unwrap();
        assert_eq!(fairness.loop_positions, 1);
        assert_eq!(fairness.rules[0].enabled_count, usize::from(enabled));
        assert_eq!(fairness.rules[0].rejects, enabled);
        assert_eq!(fairness.rules[0].satisfied_count, 0);
    }
    assert!(
        model
            .validate_pinned_lasso(
                &query,
                &[Value::Bool(false)],
                schedule.start,
                [Ok::<_, Infallible>(TemporalStep::Stutter(initial.clone()))],
                &Meter::new(None),
            )
            .is_ok()
    );
}

#[test]
fn named_noop_can_open_the_loop_under_changed_policy() {
    let model = model();
    let initial = vec![Value::Bool(false)];
    let mut observed = Vec::new();
    let report = model.project_pinned_lasso(
        &query(lit(true), current()),
        &[Value::Bool(true)],
        start(&initial, 1),
        |_| Ok::<_, Infallible>(named(0)),
        &Meter::new(None),
        |index, state| {
            observed.push((index, state.clone()));
            Ok(())
        },
    );
    assert_eq!(report.result, Ok(()));
    assert_eq!(observed, [(0, initial), (1, vec![Value::Bool(true)])]);
    assert_eq!(report.observations.loop_closed, Some(false));
    assert_eq!(report.observations.first_response, Some(1));
    assert!(report.observations.fairness.is_none());
}

#[test]
fn a_block_stops_before_suffix_or_fairness_and_preserves_trigger() {
    let model = model();
    let initial = vec![Value::Bool(false)];
    let report = model.project_pinned_lasso(
        &query(lit(true), current()),
        &[Value::Bool(false)],
        start(&initial, 2),
        |index| {
            assert_eq!(index, 0);
            Ok::<_, Infallible>(named(1))
        },
        &Meter::new(None),
        |index, _| {
            assert_eq!(index, 0);
            Ok(())
        },
    );
    assert_eq!(report.result, Ok(()));
    assert_eq!(
        report.observations.path,
        Some(ScheduleOutcome::Blocked { call: 1 })
    );
    assert_eq!(report.observations.trigger, Some(true));
    assert_eq!(report.observations.loop_closed, None);
    assert!(report.observations.fairness.is_none());
}

#[test]
fn fairness_counts_state_pairs_even_when_another_action_labels_the_call() {
    let model = model();
    let initial = vec![Value::Bool(false)];
    let report = model.project_pinned_lasso(
        &query(lit(true), lit(false)),
        &[Value::Bool(true)],
        start(&initial, 2),
        |_| Ok::<_, Infallible>(named(0)),
        &Meter::new(None),
        |_, _| Ok(()),
    );
    assert_eq!(report.result, Ok(()));
    let fairness = report.observations.fairness.unwrap();
    let row = &fairness.rules[0];
    assert_eq!(
        (
            row.enabled_count,
            row.satisfied_count,
            row.first_satisfied,
            row.rejects
        ),
        (1, 1, Some(0), false)
    );
}

#[test]
fn cutoff_keeps_the_closed_path_while_fairness_is_incomplete() {
    let model = model();
    let initial = vec![Value::Bool(false)];
    let query = query(lit(true), current());
    let execute = |meter: &Meter| {
        model.project_pinned_lasso(
            &query,
            &[Value::Bool(true)],
            start(&initial, 1),
            |_| Ok::<_, Infallible>(TemporalCall::Stutter),
            meter,
            |_, _| Ok(()),
        )
    };
    let meter = Meter::new(None);
    let complete = execute(&meter);
    assert_eq!(complete.result, Ok(()));
    let mut interrupted_closed_loop = false;
    for limit in 0..=meter.work() + 1 {
        let bounded = Meter::new(Some(limit));
        let partial = execute(&bounded);
        assert!(bounded.work() <= limit);
        if limit < meter.work() {
            assert_eq!(
                partial.result,
                Err(ScheduleFailure::Validation(ReplayError::Cutoff))
            );
            assert!(partial.observations.fairness.is_none());
            if partial.observations.loop_closed == Some(true) {
                interrupted_closed_loop = true;
                assert_eq!(partial.observations.path, Some(ScheduleOutcome::Completed));
                assert_eq!(partial.observations.completed, 1);
                assert_eq!(partial.observations.trigger, Some(true));
            }
        } else {
            assert_eq!(partial, complete);
        }
    }
    assert!(interrupted_closed_loop);
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]
    #[test]
    fn projected_prefix_and_loop_match_a_boolean_oracle(
        enabled in proptest::bool::ANY,
        calls in proptest::collection::vec(0..3_u8, 1..=5),
        indices in (0..8_usize, 0..8_usize),
    ) {
        use proptest::{prop_assert, prop_assert_eq};

        let loop_start = indices.0 % calls.len();
        let trigger = indices.1 % (loop_start + 1);
        let model = model();
        let initial = vec![Value::Bool(false)];
        let mut selected = start(&initial, calls.len());
        selected.start.loop_start = loop_start;
        selected.start.trigger = trigger;
        let mut states = vec![false];
        let mut blocked = None;
        for (index, call) in calls.iter().enumerate() {
            let source = *states.last().unwrap();
            match call {
                0 => states.push(source),
                1 => states.push(source ^ enabled),
                2 if enabled && !source => states.push(true),
                2 => {
                    blocked = Some(index + 1);
                    break;
                }
                _ => unreachable!(),
            }
        }

        let mut observed = Vec::new();
        let report = model.project_pinned_lasso(
            &query(not(current()), current()), &[Value::Bool(enabled)], selected,
            |index| Ok::<_, Infallible>(match calls[index] {
                0 => TemporalCall::Stutter,
                1 => named(0),
                2 => named(1),
                _ => unreachable!(),
            }),
            &Meter::new(None),
            |index, state| {
                observed.push((index, state[0].clone()));
                Ok(())
            },
        );
        prop_assert_eq!(report.result, Ok(()));
        let evidence = report.observations;
        prop_assert_eq!(evidence.completed, states.len() - 1);
        prop_assert_eq!(evidence.trigger, states.get(trigger).map(|state| !state));
        prop_assert_eq!(evidence.first_response, (trigger..states.len()).find(|&index| states[index]));
        prop_assert_eq!(observed, states.iter().copied().enumerate()
            .map(|(index, value)| (index, Value::Bool(value))).collect::<Vec<_>>());
        if let Some(call) = blocked {
            prop_assert_eq!(evidence.path, Some(ScheduleOutcome::Blocked { call }));
            prop_assert_eq!(evidence.loop_closed, None);
            prop_assert!(evidence.fairness.is_none());
        } else {
            prop_assert_eq!(evidence.path, Some(ScheduleOutcome::Completed));
            let closed = states[loop_start] == states[calls.len()];
            prop_assert_eq!(evidence.loop_closed, Some(closed));
            if closed {
                let pairs = states[loop_start..].windows(2);
                let enabled_count = pairs.clone().filter(|pair| enabled && !pair[0]).count();
                let occurrence_count = pairs.filter(|pair| enabled && !pair[0] && pair[1]).count();
                let fairness = evidence.fairness.unwrap();
                let rule = &fairness.rules[0];
                prop_assert_eq!(rule.enabled_count, enabled_count);
                prop_assert_eq!(rule.satisfied_count, occurrence_count);
                prop_assert_eq!(rule.rejects, occurrence_count == 0 && enabled_count == calls.len() - loop_start);
            } else {
                prop_assert!(evidence.fairness.is_none());
            }
        }
    }
}

#[test]
fn a_bound_obligation_ignores_responses_before_its_nonzero_trigger() {
    let model = model();
    let initial = vec![Value::Bool(false)];
    let predicate = Expr::Eq(Box::new(current()), Box::new(Expr::Read(Read::Binding(0))));
    let mut query = query(predicate.clone(), predicate);
    query.responses[0].binders = vec![Sort::Bool];
    let calls = [
        named(0),
        TemporalCall::Stutter,
        named(0),
        named(0),
        named(0),
    ];
    for binding in [false, true] {
        let bindings = [Value::Bool(binding)];
        let schedule = LassoSchedule {
            start: LassoStart {
                initial: &initial,
                trigger: 2,
                loop_start: 3,
                response: 0,
                bindings: &bindings,
            },
            calls: calls.len(),
        };
        let report = model.project_pinned_lasso(
            &query,
            &[Value::Bool(true)],
            schedule,
            |index| Ok::<_, Infallible>(calls[index].clone()),
            &Meter::new(None),
            |_, _| Ok(()),
        );
        assert_eq!(report.result, Ok(()));
        let evidence = report.observations;
        assert_eq!(evidence.trigger, Some(binding));
        assert_eq!(evidence.first_response, Some(if binding { 2 } else { 3 }));
        assert_eq!(evidence.loop_closed, Some(true));
        let fairness = evidence.fairness.unwrap();
        assert_eq!((fairness.loop_start, fairness.loop_positions), (3, 2));
        assert_eq!(fairness.rules[0].first_satisfied, Some(3));
    }
}
