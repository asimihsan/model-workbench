#![cfg(feature = "model-session-study")]

use model_workbench::{
    FrontierCall, FrontierStatus, OperationObservation, OperationPhase, SessionModel, State, Value,
    prepare, state_field,
};

const MODEL: &str = r"
model Writes {
  enum Stage { Idle, Started, Prepared, Complete }
  var stage: Stage
  var visible: Bool
  init { stage == Idle and not visible }
  action begin() when stage == Idle { stage := Started visible := true }
  action prepareWrite() when stage == Started { stage := Prepared }
  action commitWrite() when stage == Prepared { stage := Complete }
  action replayCached() when stage == Started { stage := Complete }
  action outsideCommand() when stage == Started { stage := Complete }
  action cachedReply() when stage == Idle { stage := Complete visible := true }
  invariant Typed = true
  scenario S {}
  check Typed in S
}";
const BUDGET: u64 = 100_000;

fn named(name: &str) -> FrontierCall {
    FrontierCall::named(name, [])
}

#[derive(Clone, Default)]
struct History(Vec<String>);

fn observe(
    phase: OperationPhase,
    _: &State,
    call: &FrontierCall,
    state: &State,
    history: &History,
) -> Result<OperationObservation<History>, model_workbench::Diagnostic> {
    let FrontierCall::Named { action, .. } = call else {
        panic!("only these named moves are admitted");
    };
    assert_eq!(phase == OperationPhase::Entry, history.0.is_empty());
    let mut history = history.clone();
    history.0.push(action.clone());
    if state_field(state, "stage") == Some(&Value::atom("Stage", "Complete")) {
        return Ok(OperationObservation::Finished(
            (state_field(state, "visible") == Some(&Value::Bool(true))).then_some(history),
        ));
    }
    Ok(OperationObservation::Pending(history))
}

#[test]
fn completing_an_operation_requires_more_than_matching_intermediate_fields() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Typed").unwrap();
    let instance = model.bind(None, BUDGET).unwrap();
    let fresh = |work| {
        instance
            .observation_frontier(work, 8, |_| Ok(Some(History::default())))
            .unwrap()
    };
    let entry = [named("begin")];
    let internal = [
        named("prepareWrite"),
        named("commitWrite"),
        named("replayCached"),
    ];

    let mut frontier = fresh(BUDGET);
    let start = frontier.example_path().unwrap();
    assert_eq!(
        frontier
            .advance_operation(&entry, &internal, 1, observe)
            .unwrap(),
        FrontierStatus::Unresolved { step: 1 }
    );
    assert_eq!(frontier.example_path(), Some(start.clone()));
    assert!(frontier.histories().next().unwrap().1.0.is_empty());

    let mut frontier = fresh(BUDGET);
    assert_eq!(
        frontier
            .advance_operation(&entry, &internal, 2, observe)
            .unwrap(),
        FrontierStatus::Compatible { step: 1, paths: 2 }
    );
    let histories: Vec<_> = frontier
        .histories()
        .map(|(state, history)| {
            assert_eq!(
                state_field(state, "stage"),
                Some(&Value::atom("Stage", "Complete"))
            );
            history.0.iter().map(String::as_str).collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        histories,
        [
            vec!["begin", "replayCached"],
            vec!["begin", "prepareWrite", "commitWrite"]
        ]
    );
    let path = frontier.example_path().unwrap();
    assert_eq!(path.steps.len(), 2);
    instance.verify_compatible_path(&path, BUDGET).unwrap();

    let exact = frontier.work();
    let mut bounded = fresh(exact);
    assert_eq!(
        bounded
            .advance_operation(&entry, &internal, 2, observe)
            .unwrap(),
        FrontierStatus::Compatible { step: 1, paths: 2 }
    );
    let mut bounded = fresh(exact - 1);
    assert_eq!(
        bounded
            .advance_operation(&entry, &internal, 2, observe)
            .unwrap(),
        FrontierStatus::Unresolved { step: 1 }
    );
    assert_eq!(bounded.example_path(), Some(start));
}

#[test]
fn only_allowlisted_internal_calls_can_explain_an_operation() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Typed").unwrap();
    let instance = model.bind(None, BUDGET).unwrap();
    let fresh = || {
        instance
            .observation_frontier(BUDGET, 8, |_| Ok(Some(History::default())))
            .unwrap()
    };
    let mut frontier = fresh();
    assert_eq!(
        frontier
            .advance_operation(&[named("begin")], &[named("commitWrite")], 2, observe)
            .unwrap(),
        FrontierStatus::Mismatch { step: 1 }
    );
    let mut explicitly_allowed = fresh();
    assert_eq!(
        explicitly_allowed
            .advance_operation(&[named("begin")], &[named("outsideCommand")], 2, observe)
            .unwrap(),
        FrontierStatus::Compatible { step: 1, paths: 1 }
    );
    let mut immediate = fresh();
    assert_eq!(
        immediate
            .advance_operation(&[named("cachedReply")], &[], 0, observe)
            .unwrap(),
        FrontierStatus::Compatible { step: 1, paths: 1 }
    );
    instance
        .verify_compatible_path(&immediate.example_path().unwrap(), BUDGET)
        .unwrap();
}

#[test]
fn modeled_depth_is_enforced_before_dispatch_or_observation() {
    let document = prepare(
        r"
model Loop {
  var steady: Bool
  init { steady }
  action tick() when steady { steady := steady }
  invariant Safe = steady
  scenario S {}
  check Safe in S
}
",
    )
    .unwrap();
    let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
    let instance = model.bind(None, BUDGET).unwrap();
    let mut frontier = instance
        .observation_frontier(BUDGET, 1, |_| Ok(Some(0)))
        .unwrap();
    let tick = [named("tick")];
    for step in 1..=4 {
        let status = frontier
            .advance_operation(&tick, &tick, 63, |_, _, _, _, history| {
                let ticks = *history + 1;
                Ok(if ticks == step * 64 {
                    OperationObservation::Finished(Some(ticks))
                } else {
                    OperationObservation::Pending(ticks)
                })
            })
            .unwrap();
        assert_eq!(status, FrontierStatus::Compatible { step, paths: 1 });
    }
    let (path, ends) = frontier.example_operation_path().unwrap();
    assert_eq!(path.steps.len(), 256);
    assert_eq!(ends, [64, 128, 192, 256]);
    let completed_work = frontier.work();
    instance.verify_compatible_path(&path, BUDGET).unwrap();
    assert!(matches!(
        frontier.command_enabled(&tick),
        Err(model_workbench::SessionError::Diagnostic(error))
            if error.kind == model_workbench::DiagnosticKind::Cutoff
    ));
    assert_eq!(
        frontier
            .advance(&tick, |_, _, _, _| panic!("over-budget observation"))
            .unwrap(),
        FrontierStatus::Unresolved { step: 5 },
    );
    assert_eq!(
        frontier
            .advance_operation(&tick, &tick, 1, |_, _, _, _, _| panic!(
                "over-budget observation"
            ))
            .unwrap(),
        FrontierStatus::Unresolved { step: 5 },
    );
    assert_eq!(frontier.example_path(), Some(path));
    assert_eq!(frontier.work(), completed_work);
}
