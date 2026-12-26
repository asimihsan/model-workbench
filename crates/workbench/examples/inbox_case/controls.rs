use model_workbench::{OrderFailureSteps, Step, Witness};

use super::*;

fn native_evidence() -> ActionOrderEvidence {
    let report = produce(DEFAULT_WORK_LIMIT).unwrap();
    ActionOrderEvidence {
        source_sha256: report["source_sha256"].as_str().unwrap().into(),
        scenario: SCENARIO.into(),
        instance: serde_json::from_value(report["instance"].clone()).unwrap(),
        spec: order(),
        witness: serde_json::from_value(report["witness"].clone()).unwrap(),
        failure: OrderFailureSteps {
            signal: 3,
            timer: 4,
        },
    }
}

fn set(state: &mut State, field: &str, value: Value) {
    state
        .iter_mut()
        .find(|binding| binding.name == field)
        .unwrap()
        .value = value;
}

fn request_set(requests: &[&str]) -> Value {
    Value::Set(requests.iter().map(|r| atom("Request", r)).collect())
}

fn counts(first: &str, second: &str) -> Value {
    Value::Map(vec![
        (atom("Request", "First"), atom("Count", first)),
        (atom("Request", "Second"), atom("Count", second)),
    ])
}

#[test]
fn replayable_wrong_request_history_is_not_a_test_case() {
    let document = prepare(MODEL).unwrap();
    let mut evidence = native_evidence();
    let initial = evidence.witness.initial.clone();
    let mut state = initial.clone();
    let mut steps = Vec::new();

    let mut step = |action: &str, request: Option<&str>, state: &State| {
        steps.push(Step {
            action: action.into(),
            arguments: request
                .map(|request| Binding {
                    name: "r".into(),
                    value: atom("Request", request),
                })
                .into_iter()
                .collect(),
            destination: state.clone(),
        });
    };

    set(&mut state, "requests", request_set(&["First"]));
    step("submit", Some("First"), &state);
    set(&mut state, "requests", request_set(&["First", "Second"]));
    step("submit", Some("Second"), &state);
    set(&mut state, "effects", request_set(&["Second"]));
    set(&mut state, "inbox", request_set(&["Second"]));
    set(&mut state, "applications", counts("Never", "Once"));
    step("commit", Some("Second"), &state);
    set(&mut state, "phase", atom("Phase", "Down"));
    step("crash", None, &state);
    set(&mut state, "phase", atom("Phase", "Restarted"));
    step("recover", None, &state);
    set(&mut state, "effects", request_set(&["First", "Second"]));
    set(&mut state, "inbox", request_set(&["First", "Second"]));
    set(&mut state, "applications", counts("Once", "Once"));
    step("commit", Some("First"), &state);
    set(&mut state, "duplicateAfterRecovery", Value::Bool(true));
    step("duplicate", Some("First"), &state);

    evidence.witness = Witness { initial, steps };
    evidence.failure = OrderFailureSteps {
        signal: 4,
        timer: 6,
    };
    replay_action_order(
        &document,
        SCENARIO,
        &evidence.instance,
        &order(),
        &evidence,
        &Default::default(),
    )
    .unwrap();
    assert!(verify_case(&evidence).is_err());
}

#[test]
fn native_replay_rejects_tampered_case_fields() {
    let document = prepare(MODEL).unwrap();
    let original = native_evidence();
    let mutate: [fn(&mut ActionOrderEvidence); 7] = [
        |e| e.source_sha256 = "0".repeat(64),
        |e| e.instance.bindings[0].value = atom("Policy", "EffectFirst"),
        |e| e.spec.trigger = "RecoveredBoth".into(),
        |e| e.failure.signal = 2,
        |e| e.witness.steps[0].arguments[0].value = atom("Request", "Second"),
        |e| e.witness.steps[4].action = "ack".into(),
        |e| {
            set(
                &mut e.witness.steps[4].destination,
                "duplicateAfterRecovery",
                Value::Bool(false),
            )
        },
    ];
    for change in mutate {
        let mut evidence = original.clone();
        change(&mut evidence);
        let error = replay_action_order(
            &document,
            SCENARIO,
            &original.instance,
            &original.spec,
            &evidence,
            &Default::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    }
}
