//! Compare guarded schedule projection against an independent two-bit table.

use std::convert::Infallible;

use model_workbench_core::{
    Action, CheckedTemplate, Diagnostic, Edge, Expr, GroundedUpdate, Meter, Query, Read,
    ReplayError, ScheduleFailure, ScheduleOutcome, ScheduleReport, Sort, State, Step, Template,
    Value,
};
use proptest::prelude::*;

fn lit(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn model(init: Expr) -> CheckedTemplate {
    let current = |index| Expr::Read(Read::Current(index));
    let empty_head = || Expr::Head(Box::new(Expr::MakeSeq(Sort::Bool, 1, vec![])));
    let update = |name: &str, parameters, guard, writes| Action {
        name: name.into(),
        parameters,
        step: Step::Update { guard, writes },
    };
    Template {
        constants: vec![],
        facts: vec![],
        variables: vec![Sort::Bool; 3],
        init,
        actions: vec![
            update(
                "swap",
                vec![],
                lit(true),
                vec![(0, current(1)), (1, current(0))],
            ),
            update(
                "set_x",
                vec![Sort::Bool],
                lit(true),
                vec![(0, Expr::Read(Read::Binding(0)))],
            ),
            update("guarded_y", vec![], current(0), vec![(1, lit(true))]),
            Action {
                name: "relation".into(),
                parameters: vec![],
                step: Step::Relation(lit(true)),
            },
            update(
                "guarded_partial",
                vec![],
                current(0),
                vec![(1, empty_head())],
            ),
        ],
    }
    .check()
    .unwrap()
}

fn invariant() -> Query {
    Query::Invariant(Expr::Not(Box::new(Expr::Read(Read::Current(0)))))
}

fn action(action: usize, bindings: Vec<Value>) -> GroundedUpdate {
    GroundedUpdate { action, bindings }
}

fn call(code: usize) -> GroundedUpdate {
    match code {
        0 => action(0, vec![]),
        1 | 2 => action(1, vec![Value::Bool(code == 2)]),
        3 => action(2, vec![]),
        _ => unreachable!(),
    }
}

fn state(bits: [bool; 3]) -> State {
    bits.into_iter().map(Value::Bool).collect()
}

fn oracle(start: [bool; 3], calls: &[usize]) -> (ScheduleOutcome, Vec<([bool; 3], bool)>) {
    let mut states = vec![(start, !start[0])];
    for (index, &code) in calls.iter().enumerate() {
        let [x, y, frame] = states.last().unwrap().0;
        let next = match code {
            0 => [y, x, frame],
            1 => [false, y, frame],
            2 => [true, y, frame],
            3 if x => [x, true, frame],
            3 => return (ScheduleOutcome::Blocked { call: index + 1 }, states),
            _ => unreachable!(),
        };
        states.push((next, !next[0]));
    }
    (ScheduleOutcome::Completed, states)
}

fn run(
    model: &CheckedTemplate,
    start: [bool; 3],
    calls: &[usize],
    meter: &Meter,
) -> (ScheduleReport<Infallible>, Vec<(usize, State, bool)>) {
    let mut observed = Vec::new();
    let report = model.project_pinned_schedule(
        &invariant(),
        &[],
        &state(start),
        calls.iter().copied().map(|code| Ok(call(code))),
        meter,
        |index, state, truth| observed.push((index, state.clone(), truth)),
    );
    (report, observed)
}

#[test]
fn every_small_schedule_matches_the_table() {
    let model = model(lit(true));
    for x in [false, true] {
        for y in [false, true] {
            for len in 0..=4 {
                for word in 0..4_usize.pow(len) {
                    let calls: Vec<_> = (0..len).map(|i| (word >> (2 * i)) & 3).collect();
                    let start = [x, y, true];
                    let (end, states) = oracle(start, &calls);
                    let (report, observed) = run(&model, start, &calls, &Meter::new(None));
                    assert_eq!(report.outcome, Ok(end), "{start:?} {calls:?}");
                    assert_eq!(report.completed, states.len() - 1);
                    assert_eq!(
                        report.first_false,
                        states.iter().position(|(_, truth)| !truth)
                    );
                    assert_eq!(report.final_truth, states.last().map(|(_, truth)| *truth));
                    assert_eq!(
                        observed,
                        states
                            .into_iter()
                            .enumerate()
                            .map(|(index, (bits, truth))| (index, state(bits), truth))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn a_cutoff_preserves_exactly_an_observed_prefix(
        bits in proptest::array::uniform3(any::<bool>()),
        calls in proptest::collection::vec(0..4_usize, 0..=4),
    ) {
        let model = model(lit(true));
        let meter = Meter::new(None);
        let (full, expected) = run(&model, bits, &calls, &meter);
        prop_assert!(meter.work() < 1_000);
        for limit in 0..=meter.work() + 1 {
            let limited = Meter::new(Some(limit));
            let (report, observed) = run(&model, bits, &calls, &limited);
            prop_assert!(limited.work() <= limit);
            prop_assert!(expected.starts_with(&observed));
            prop_assert_eq!(report.first_false, observed.iter().position(|(_, _, truth)| !truth));
            prop_assert_eq!(report.final_truth, observed.last().map(|(_, _, truth)| *truth));
            prop_assert_eq!(report.completed, observed.len().saturating_sub(1));
            if limit < meter.work() {
                prop_assert_eq!(report.outcome, Err(ScheduleFailure::Validation(ReplayError::Cutoff)));
            } else {
                prop_assert_eq!(&report, &full);
                prop_assert_eq!(&observed, &expected);
            }
        }
    }
}

#[test]
fn a_failure_before_reconvergence_survives_a_block_and_replays() {
    let model = model(lit(true));
    let initial = state([false, false, true]);
    let mut destinations = Vec::new();
    let calls = [call(2), call(1), call(3)]
        .into_iter()
        .map(Ok::<_, Infallible>)
        .chain(std::iter::once_with(|| {
            panic!("blocked schedule read its suffix")
        }));
    let report = model.project_pinned_schedule(
        &invariant(),
        &[],
        &initial,
        calls,
        &Meter::new(None),
        |_, state, _| destinations.push(state.clone()),
    );
    assert_eq!(report.outcome, Ok(ScheduleOutcome::Blocked { call: 3 }));
    assert_eq!(report.completed, 2);
    assert_eq!(report.first_false, Some(1));
    assert_eq!(report.final_truth, Some(true));
    assert_eq!(destinations[0], destinations[2]);
    assert!(
        model
            .validate_pinned_path(
                &invariant(),
                &[],
                &initial,
                [Ok::<_, Infallible>(Edge {
                    action: 1,
                    name: "set_x".into(),
                    bindings: vec![Value::Bool(true)],
                    target: destinations[1].clone(),
                })],
                &Meter::new(None),
            )
            .is_ok()
    );
}

#[test]
fn rejected_initial_states_and_invalid_or_partial_calls_are_distinct() {
    let restricted = model(Expr::Read(Read::Current(0)));
    let ready = model(lit(true));
    let empty = model(lit(false));
    let execute = |model: &CheckedTemplate, initial: &State, calls: Vec<_>| {
        model
            .project_pinned_schedule(
                &invariant(),
                &[],
                initial,
                calls.into_iter().map(Ok::<_, Infallible>),
                &Meter::new(None),
                |_, _, _| {},
            )
            .outcome
    };
    let off = state([false, false, true]);
    let on = state([true, false, true]);
    assert_eq!(
        execute(&restricted, &off, vec![]),
        Ok(ScheduleOutcome::InitialRejected)
    );
    assert_eq!(
        execute(&restricted, &on, vec![]),
        Ok(ScheduleOutcome::Completed)
    );
    assert_eq!(
        execute(&restricted, &vec![], vec![]),
        Err(ScheduleFailure::Validation(ReplayError::BadInitial))
    );
    assert_eq!(
        execute(&empty, &off, vec![]),
        Err(ScheduleFailure::Validation(ReplayError::NoInitialState))
    );
    assert_eq!(
        execute(&ready, &on, vec![action(1, vec![])]),
        Err(ScheduleFailure::InvalidCall { call: 1 })
    );
    assert_eq!(
        execute(&ready, &on, vec![action(3, vec![])]),
        Err(ScheduleFailure::UnsupportedRelation { call: 1 })
    );
    assert_eq!(
        execute(&ready, &off, vec![action(4, vec![])]),
        Ok(ScheduleOutcome::Blocked { call: 1 })
    );
    assert_eq!(
        execute(&ready, &on, vec![action(4, vec![])]),
        Err(ScheduleFailure::Validation(ReplayError::Evaluation(
            Diagnostic::EmptyHead
        )))
    );
}

#[test]
fn changing_the_pin_recomputes_initial_truth_and_destinations() {
    let policy = Expr::Read(Read::Constant(0));
    let x = Expr::Read(Read::Current(0));
    let template = Template {
        constants: vec![(Sort::Bool, None)],
        facts: vec![],
        variables: vec![Sort::Bool],
        init: Expr::Not(Box::new(x.clone())),
        actions: vec![Action {
            name: "apply_policy".into(),
            parameters: vec![],
            step: Step::Update {
                guard: lit(true),
                writes: vec![(0, policy.clone())],
            },
        }],
    };
    let model = template.clone().check().unwrap();
    let invariant = Query::Invariant(Expr::Eq(Box::new(x), Box::new(policy.clone())));
    for enabled in [false, true] {
        let mut observed = Vec::new();
        let report = model.project_pinned_schedule(
            &invariant,
            &[Value::Bool(enabled)],
            &vec![Value::Bool(false)],
            [Ok::<_, Infallible>(action(0, vec![]))],
            &Meter::new(None),
            |index, state, truth| observed.push((index, state[0].clone(), truth)),
        );
        assert_eq!(report.outcome, Ok(ScheduleOutcome::Completed));
        assert_eq!(report.completed, 1);
        assert_eq!(report.first_false, enabled.then_some(0));
        assert_eq!(
            observed,
            [
                (0, Value::Bool(false), !enabled),
                (1, Value::Bool(enabled), true)
            ]
        );
    }

    let restricted = Template {
        facts: vec![policy],
        ..template
    }
    .check()
    .unwrap();
    let rejected = restricted.project_pinned_schedule(
        &invariant,
        &[Value::Bool(false)],
        &vec![Value::Bool(false)],
        std::iter::once_with(|| -> Result<GroundedUpdate, Infallible> {
            panic!("inadmissible instance read a call")
        }),
        &Meter::new(None),
        |_, _, _| panic!("inadmissible instance emitted a state"),
    );
    assert_eq!(
        rejected.outcome,
        Err(ScheduleFailure::Validation(ReplayError::NoInstance))
    );
    assert_eq!(rejected.final_truth, None);
}

#[test]
fn a_later_evaluation_error_keeps_the_preceding_failed_invariant() {
    let model = model(lit(true));
    let off = state([false, false, true]);
    let attempt = |calls: Vec<_>| {
        model.project_pinned_schedule(
            &invariant(),
            &[],
            &off,
            calls.into_iter().map(Ok::<_, Infallible>),
            &Meter::new(None),
            |_, _, _| {},
        )
    };
    let invalid = attempt(vec![action(1, vec![Value::Atom("Other".into(), 0)])]);
    assert_eq!(
        invalid.outcome,
        Err(ScheduleFailure::InvalidCall { call: 1 })
    );
    let partial = attempt(vec![call(2), action(4, vec![])]);
    assert_eq!(
        partial.outcome,
        Err(ScheduleFailure::Validation(ReplayError::Evaluation(
            Diagnostic::EmptyHead
        )))
    );
    assert_eq!(partial.completed, 1);
    assert_eq!(partial.first_false, Some(1));
    assert_eq!(partial.final_truth, Some(false));
}
