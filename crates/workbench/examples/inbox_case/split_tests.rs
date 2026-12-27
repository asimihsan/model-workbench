use super::*;
use crate::{DEFAULT_WORK_LIMIT, cutoff};
use model_workbench::{DiagnosticKind, State, Step};

fn set(state: &mut State, name: &str, value: Value) {
    state
        .iter_mut()
        .find(|binding| binding.name == name)
        .unwrap()
        .value = value;
}

fn request_set(names: &[&str]) -> Value {
    Value::Set(names.iter().map(|name| atom("Request", name)).collect())
}

#[test]
fn split_case_charges_the_independent_atomic_check_search_and_replay() {
    let report = produce(DEFAULT_WORK_LIMIT).unwrap();
    let work = |name: &str| -> u64 { report["work"][name].as_str().unwrap().parse().unwrap() };
    let atomic = work("atomic_check");
    let searched = atomic + work("search");
    let complete = searched + work("replay");
    for limit in [0, atomic, searched, complete - 1] {
        assert!(cutoff(produce(limit).unwrap_err().as_ref()), "{limit}");
    }
    assert_eq!(produce(complete).unwrap(), report);
    let document = checked_document().unwrap();
    let bytes = report["trace_json"].as_str().unwrap().as_bytes();
    let projected = replay(&document, bytes, None).unwrap();
    assert_eq!(projected.selection.scenario, SCENARIO);
    assert_eq!(projected.selection.property, PROPERTY);
    assert_eq!(
        verify_case(&projected.witness).unwrap(),
        report["request"].as_str().unwrap()
    );
}

#[test]
fn split_replay_can_pass_a_schedule_that_does_not_isolate_one_request() {
    let document = checked_document().unwrap();
    let mut report = check(&document, SCENARIO, PROPERTY, None).unwrap();
    let witness = report.witness.as_mut().unwrap();
    let chosen = verify_case(witness).unwrap();
    let other = REQUESTS.into_iter().find(|&name| name != chosen).unwrap();
    let mut state = witness.initial.clone();
    set(&mut state, "requests", request_set(&[other]));
    for step in &mut witness.steps {
        set(&mut step.destination, "requests", request_set(&REQUESTS));
    }
    witness.steps.insert(
        0,
        Step {
            action: "submit".into(),
            arguments: vec![Binding {
                name: "r".into(),
                value: atom("Request", other),
            }],
            destination: state,
        },
    );
    let replay = replay(&document, &encode_trace(&report).unwrap(), None).unwrap();
    assert!(verify_case(&replay.witness).is_err());
}

#[test]
fn split_replay_rejects_a_second_apply_after_the_marker_persists() {
    let document = checked_document().unwrap();
    let mut report = check(&document, SCENARIO, PROPERTY, None).unwrap();
    let witness = report.witness.as_mut().unwrap();
    let chosen = verify_case(witness).unwrap();
    let inbox = request_set(&[chosen]);
    let apply = &witness.steps[1];
    let arguments = apply.arguments.clone();
    let mut marker = apply.destination.clone();
    set(&mut marker, "inbox", inbox.clone());
    set(&mut marker, "pending", atom("Write", "Idle"));
    for step in &mut witness.steps[2..] {
        set(&mut step.destination, "inbox", inbox.clone());
    }
    witness.steps.insert(
        2,
        Step {
            action: "recordMarker".into(),
            arguments,
            destination: marker,
        },
    );
    let error = replay(&document, &encode_trace(&report).unwrap(), None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    assert_eq!(error.message, "invalid witness edge 6");
}
