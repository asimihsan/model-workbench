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
  action queuedBegin() when stage == Idle { stage := Started visible := true }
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

#[test]
fn normalized_operations_check_the_reply_only_at_modeled_completion() {
    use model_workbench::check_operation_recording;
    use model_workbench_protocol::recording::operations::{
        OperationRecordingCheck, OperationRecordingOutcome,
    };
    use serde_json::json;
    use sha2::{Digest, Sha256};

    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Typed").unwrap();
    let bound = model.bind(None, BUDGET).unwrap();
    let mut mapping = json!({
        "schema": "model-workbench/operation-mapping/v1",
        "observations": {
            "schema": "model-workbench/observation-mapping/v1",
            "revision": "example",
            "fields": [{"field": "visible", "required": true}],
            "commands": [{
                "command": "write",
                "parameters": [],
                "alternatives": [{
                    "action": "begin",
                    "when": [],
                    "arguments": [],
                    "reply": {"kind": "destination", "field": "stage", "cases": [
                        {"value": Value::atom("Stage", "Complete"), "reply": "ok"}
                    ]}
                }]
            }]
        },
        "operations": [{
            "command": "write",
            "internal": [
                {"action": "prepareWrite", "arguments": []},
                {"action": "commitWrite", "arguments": []}
            ],
            "internal_steps": 2,
            "complete_when": [{"name": "stage", "value": Value::atom("Stage", "Complete")}]
        }]
    });
    let compare = |mapping: &serde_json::Value, reply: &str, limit: u64| {
        let mapping = serde_json::to_vec(mapping).unwrap();
        let mapping_sha256: String = Sha256::digest(&mapping)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let recording = json!({
            "schema": "model-workbench/recording/v1",
            "source_sha256": document.source_sha256(),
            "scenario": "S",
            "property": "Typed",
            "instance": bound.configuration(),
            "implementation_revision": "independently-observed",
            "mapping_revision": "example",
            "mapping_sha256": mapping_sha256,
            "initial": [{"name": "visible", "value": Value::Bool(false)}],
            "steps": [{
                "command": "write",
                "arguments": [],
                "reply": reply,
                "destination": [{"name": "visible", "value": Value::Bool(true)}]
            }],
            "completion": "complete"
        });
        let report = check_operation_recording(
            &document,
            "S",
            &mapping,
            &serde_json::to_vec(&recording).unwrap(),
            limit,
        )
        .unwrap();
        let request = json!({"operation":"check_recording","mapping_kind":"operation",
            "source":MODEL,"scenario":"S","mapping":String::from_utf8(mapping).unwrap(),
            "recording":recording.to_string(),"work_limit":limit.to_string()});
        let result: serde_json::Value =
            serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string()))
                .unwrap();
        assert_eq!(result["report"], json!(report), "{result}");
        report
    };
    let report = compare(&mapping, "ok", BUDGET);
    let OperationRecordingOutcome::Matched { command_ends, path } = &report.result else {
        panic!("{report:?}");
    };
    assert_eq!(command_ends, &[3]);
    assert_eq!(
        path.steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["begin", "prepareWrite", "commitWrite"]
    );
    assert!(OperationRecordingCheck::decode(&serde_json::to_vec(&report).unwrap()).is_ok());
    mapping["observations"]["commands"][0]["alternatives"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "action": "queuedBegin",
            "when": [],
            "arguments": [],
            "reply": {"kind": "literal", "value": "queued"}
        }));
    let OperationRecordingOutcome::Matched { path, .. } =
        compare(&mapping, "queued", BUDGET).result
    else {
        panic!("the reply must retain its distinct modeled entry");
    };
    assert_eq!(path.steps.first().unwrap().action, "queuedBegin");
    let OperationRecordingOutcome::Mismatch {
        step,
        expected_examples,
        ..
    } = compare(&mapping, "wrong", BUDGET).result
    else {
        panic!("neither modeled entry has the wrong reply");
    };
    assert_eq!(step, 1);
    assert_eq!(
        expected_examples
            .iter()
            .map(|example| { (example.action.as_deref(), example.reply.as_deref()) })
            .collect::<Vec<_>>(),
        [
            (Some("begin"), Some("ok")),
            (Some("queuedBegin"), Some("queued"))
        ]
    );
    mapping["observations"]["commands"][0]["alternatives"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(matches!(
        compare(&mapping, "ok", report.work.0 - 1).result,
        OperationRecordingOutcome::Unresolved { step: 1, .. }
    ));
    mapping["operations"][0]["internal_steps"] = json!(1);
    assert!(matches!(
        compare(&mapping, "ok", BUDGET).result,
        OperationRecordingOutcome::Unresolved { step: 1, .. }
    ));
    mapping["operations"][0]["internal_steps"] = json!(2);
    mapping["operations"][0]["internal"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(matches!(
        compare(&mapping, "ok", BUDGET).result,
        OperationRecordingOutcome::Mismatch { step: 1, .. }
    ));
}

#[test]
fn operation_frontier_matches_independent_paths_for_every_internal_allowlist() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Typed").unwrap();
    let instance = model.bind(None, BUDGET).unwrap();
    let actions = ["prepareWrite", "commitWrite", "replayCached"];
    for mask in 0..(1 << actions.len()) {
        let allowed = |index| (mask & (1 << index)) != 0;
        let calls = actions
            .iter()
            .enumerate()
            .filter(|(index, _)| allowed(*index))
            .map(|(_, name)| named(name))
            .collect::<Vec<_>>();
        for limit in 0..=3 {
            let mut frontier = instance
                .observation_frontier(BUDGET, 8, |_| Ok(Some(History::default())))
                .unwrap();
            let actual = frontier
                .advance_operation(&[named("begin")], &calls, limit, observe)
                .unwrap();
            // Independently enumerate both complete paths and the pending
            // prefixes reachable when exploration hits this length.
            let pending = limit == 0 || (limit == 1 && allowed(0));
            let mut paths = Vec::new();
            if limit >= 1 && allowed(2) {
                paths.push(vec!["begin", "replayCached"]);
            }
            if limit >= 2 && allowed(0) && allowed(1) {
                paths.push(vec!["begin", "prepareWrite", "commitWrite"]);
            }
            if pending {
                assert_eq!(actual, FrontierStatus::Unresolved { step: 1 });
                assert_eq!(frontier.example_path().unwrap().steps.len(), 0);
            } else if paths.is_empty() {
                assert_eq!(actual, FrontierStatus::Mismatch { step: 1 });
            } else {
                assert_eq!(
                    actual,
                    FrontierStatus::Compatible {
                        step: 1,
                        paths: paths.len()
                    }
                );
                let actual_paths = frontier
                    .histories()
                    .map(|(_, history)| history.0.iter().map(String::as_str).collect::<Vec<_>>())
                    .collect::<Vec<_>>();
                assert_eq!(actual_paths, paths);
                instance
                    .verify_compatible_path(&frontier.example_path().unwrap(), BUDGET)
                    .unwrap();
            }
        }
    }
}
