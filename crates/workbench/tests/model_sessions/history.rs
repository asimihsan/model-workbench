use std::{cell::Cell, collections::BTreeSet};

use model_workbench::{
    AtMostOnce, Binding, HistoryStatus, HistoryUpdate, RequestSlot, SessionCall, SessionModel,
    SessionPrefix, State, Step, Value, prepare, state_field,
};

use super::LIMIT;

const MODEL: &str = r#"
model HistoryFixture {
    enum Actor { Alice, Bob }
    var ready: Bool
    init { true }
    action choose(actor: Actor) where { true }
    action mark(actor: Actor) when true { ready := ready }
    invariant Defined = true
    scenario S {}
    check Defined in S
}
"#;

fn ready(state: &State) -> bool {
    let Some(Value::Bool(value)) = state_field(state, "ready") else {
        panic!("missing Boolean ready field");
    };
    *value
}

fn actor(step: &Step) -> &str {
    let Value::Atom(actor) = &step.arguments[0].value else {
        panic!("missing Actor argument");
    };
    assert_eq!(actor.sort, "Actor");
    actor.name.as_str()
}

fn update(marked: bool, source: &State, step: &Step) -> HistoryUpdate<bool> {
    let saw_mark = step.action == "mark" && actor(step) == "Alice";
    if saw_mark {
        assert_eq!(source, &step.destination);
    }
    HistoryUpdate {
        history: marked || saw_mark,
        alarm: marked && saw_mark,
    }
}

fn mark() -> SessionCall {
    SessionCall::new(
        "mark",
        [Binding::new("actor", Value::atom("Actor", "Alice"))],
    )
}

#[test]
fn projected_edges_are_independent_of_reachable_observer_histories() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let initial = bound.open(LIMIT).unwrap().initial_states().unwrap();
    assert_eq!(
        initial.iter().map(ready).collect::<BTreeSet<_>>(),
        BTreeSet::from([false, true])
    );
    let mut pending = initial
        .into_iter()
        .map(|state| (state, Vec::<SessionCall>::new()))
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();

    while let Some((start, calls)) = pending.pop() {
        let run = bound.run(Some(&start), &calls, LIMIT).unwrap();
        assert!(run.failure.is_none());
        let observed = bound
            .observe_history(&run.prefix, LIMIT, 10, |_| false, update)
            .unwrap();
        assert_eq!(observed.status, HistoryStatus::Complete);
        let marked = *observed.history.unwrap();
        let mut application = bound.open(LIMIT).unwrap();
        application.select_initial(&start).unwrap();
        for call in &calls {
            application
                .apply_to(
                    &call.action,
                    &call.arguments,
                    call.destination.as_ref().unwrap(),
                )
                .unwrap();
        }
        let current = ready(&application.state().unwrap());
        if !seen.insert((current, marked)) {
            continue;
        }

        let expected = ["Alice", "Bob"]
            .into_iter()
            .flat_map(|name| {
                [
                    ("choose", name, false),
                    ("choose", name, true),
                    ("mark", name, current),
                ]
            })
            .collect::<BTreeSet<_>>();
        let edges = application.enabled_edges().unwrap();
        let projected = edges
            .iter()
            .map(|step| (step.action.as_str(), actor(step), ready(&step.destination)))
            .collect::<BTreeSet<_>>();
        assert_eq!(projected, expected);
        assert_eq!(edges.len(), expected.len());

        // This filter would appear valid on the unmarked history. The
        // marked history at the same state exposes its lost self-loop.
        let suppresses_on_one_history = projected
            .iter()
            .copied()
            .filter(|edge| !(marked && edge.0 == "mark" && edge.1 == "Alice"))
            .collect::<BTreeSet<_>>();
        assert_eq!(suppresses_on_one_history == expected, !marked);

        for edge in edges {
            let mut next = calls.clone();
            next.push(SessionCall::new(edge.action, edge.arguments).choosing(edge.destination));
            pending.push((start.clone(), next));
        }
    }
    assert_eq!(
        seen,
        BTreeSet::from([(false, false), (false, true), (true, false), (true, true)])
    );
}

#[test]
fn observation_limit_and_alarms_never_change_verified_work_or_state() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let initial = vec![Binding::new("ready", Value::Bool(false))];
    let run = bound
        .run(Some(&initial), &[mark(), mark(), mark()], LIMIT)
        .unwrap();
    assert!(run.failure.is_none());
    let model_work = bound.verify_prefix(&run.prefix, LIMIT).unwrap();
    for limit in 0..=4 {
        let observed = bound
            .observe_history(&run.prefix, model_work, limit, |_| false, update)
            .unwrap();
        assert_eq!(observed.model_work, model_work);
        assert_eq!(observed.observed_steps, limit.min(3));
        assert_eq!(observed.history.as_deref(), Some(&(limit > 0)));
        assert_eq!(observed.first_alarm, (limit >= 2).then_some(2));
        assert_eq!(
            observed.status,
            if limit < 3 {
                HistoryStatus::StepLimit
            } else {
                HistoryStatus::Complete
            }
        );
    }
    let oversized = bound
        .observe_history::<[u8; 8 * 1024 * 1024]>(
            &run.prefix,
            model_work,
            3,
            |_| panic!("oversized history was initialized"),
            |_, _, _| panic!("oversized history was updated"),
        )
        .unwrap();
    assert_eq!(oversized.status, HistoryStatus::HistorySizeLimit);
    assert_eq!(oversized.model_work, model_work);
    assert!(oversized.history.is_none());

    let invoked = Cell::new(false);
    let observe = |prefix: &SessionPrefix, budget| {
        bound.observe_history(
            prefix,
            budget,
            0,
            |_| invoked.set(true),
            |(), _, _| panic!("invalid path was observed"),
        )
    };
    assert_eq!(
        observe(&run.prefix, model_work - 1).unwrap_err(),
        bound
            .verify_prefix(&run.prefix, model_work - 1)
            .unwrap_err(),
    );
    let mut bad = run.prefix;
    bad.steps[2].transition.destination[0].value = Value::Bool(true);
    assert_eq!(
        observe(&bad, LIMIT).unwrap_err(),
        bound.verify_prefix(&bad, LIMIT).unwrap_err(),
    );
    assert!(!invoked.get());
}

#[test]
fn observer_receives_each_source_and_chosen_destination_in_order() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let state = |ready| vec![Binding::new("ready", Value::Bool(ready))];
    let choose = |actor, ready| {
        SessionCall::new(
            "choose",
            [Binding::new("actor", Value::atom("Actor", actor))],
        )
        .choosing(state(ready))
    };
    let run = bound
        .run(
            Some(&state(false)),
            &[choose("Bob", true), mark(), choose("Alice", false)],
            LIMIT,
        )
        .unwrap();
    assert!(run.failure.is_none());
    let mut events = Vec::new();
    bound
        .observe_history(
            &run.prefix,
            LIMIT,
            3,
            |_| false,
            |history, source, step| {
                events.push((
                    ready(source),
                    step.action.clone(),
                    actor(step).to_owned(),
                    ready(&step.destination),
                ));
                update(history, source, step)
            },
        )
        .unwrap();
    assert_eq!(
        events,
        [
            (false, "choose".to_owned(), "Bob".to_owned(), true),
            (true, "mark".to_owned(), "Alice".to_owned(), true),
            (true, "choose".to_owned(), "Alice".to_owned(), false),
        ],
    );
}

#[test]
fn inbox_observer_keeps_committed_request_history_across_restart() {
    let source = include_str!("../../../../examples/durable-inbox/durable_inbox.model");
    let document = prepare(source).unwrap();
    let request = Value::atom("Request", "First");
    let for_request = |action| SessionCall::new(action, [Binding::new("r", request.clone())]);
    for (scenario, after_restart, expected_alarm) in [
        ("Safe", "duplicate", None),
        ("Forgotten", "commit", Some(5)),
    ] {
        let model = SessionModel::prepare(&document, scenario, "Defined").unwrap();
        let bound = model.bind(None, LIMIT).unwrap();
        let calls = [
            for_request("submit"),
            for_request("commit"),
            SessionCall::new("crash", []),
            SessionCall::new("recover", []),
            for_request(after_restart),
        ];
        let run = bound.run(None, &calls, LIMIT).unwrap();
        assert!(run.failure.is_none());
        let observed = bound
            .observe_history(
                &run.prefix,
                LIMIT,
                calls.len(),
                |_| AtMostOnce::default(),
                |history, _, step| {
                    let effect = step.action == "commit"
                        && step.arguments.iter().any(|arg| arg.value == request);
                    if effect {
                        history.applied(RequestSlot::new(0).unwrap())
                    } else {
                        HistoryUpdate {
                            history,
                            alarm: false,
                        }
                    }
                },
            )
            .unwrap();
        assert_eq!(observed.status, HistoryStatus::Complete);
        assert!(
            observed
                .history
                .unwrap()
                .applied(RequestSlot::new(0).unwrap())
                .alarm
        );
        assert_eq!(observed.first_alarm, expected_alarm);
    }
}
