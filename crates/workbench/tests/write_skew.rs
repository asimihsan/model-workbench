// SPDX-License-Identifier: MPL-2.0

use model_workbench::{
    BehaviorPath, ContrastAssessment, ContrastOptions, ContrastStatus, DiagnosticKind, Outcome,
    Value, assess_behavior_contrast, check, encode_trace, prepare, replay,
};

const SOURCE: &str = include_str!("../../../examples/write-skew/write_skew.model");

#[test]
fn validation_blocks_the_stale_commit_and_can_abort_from_the_same_prefix() {
    let document = prepare(SOURCE).unwrap();
    let snapshot = check(&document, "Snapshot", "SomeOnline", None).unwrap();
    assert_eq!(snapshot.outcome, Outcome::Violation);
    let trace = encode_trace(&snapshot).unwrap();
    let witness = replay(&document, &trace, None).unwrap().witness;
    let [read_one, read_two, commit, stale_commit] = &witness.steps[..] else {
        panic!("expected the shortest four-call violation");
    };
    assert_eq!(
        [
            &*read_one.action,
            &*read_two.action,
            &*commit.action,
            &*stale_commit.action
        ],
        ["begin", "begin", "commit", "commit"]
    );
    assert_ne!(commit.arguments, stale_commit.arguments);

    let contrast = assess_behavior_contrast(
        &document,
        "SomeOnline",
        "Snapshot",
        "ReadValidated",
        &ContrastOptions {
            baseline_trace: Some(&trace),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(contrast.status, ContrastStatus::Complete);
    assert_eq!(
        contrast.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Holds
    );
    let Some(ContrastAssessment::Behavior(assessment)) = contrast.assessment else {
        panic!("expected behavior contrast");
    };
    assert_eq!(assessment.completed_steps, 3);
    assert!(assessment.first_difference.is_none());
    assert_eq!(assessment.final_alternative_truth, Some(true));
    let BehaviorPath::Blocked(blocked) = assessment.path else {
        panic!("expected the stale commit to be blocked");
    };
    assert_eq!((blocked.call, blocked.source_state), (4, 3));
    assert_eq!(blocked.action, "commit");
    assert_eq!(blocked.arguments, stale_commit.arguments);
    let Value::Atom(worker) = &blocked.arguments[0].value else {
        panic!("expected a worker in the blocked call");
    };

    // The stale abort can have either read order. Both give the same
    // source after the first commit, so replay with the actual prefix.
    let property = format!("StaleReadAbort{}", worker.name);
    let mut abort = check(&document, "ReadValidated", &property, None).unwrap();
    assert_eq!(abort.outcome, Outcome::Found);
    let abort_witness = abort.witness.as_mut().unwrap();
    assert_eq!(abort_witness.steps.len(), 4);
    assert_eq!(abort_witness.steps[2].destination, commit.destination);
    assert_eq!(abort_witness.steps[3].action, "abort");
    assert_eq!(abort_witness.steps[3].arguments, stale_commit.arguments);
    abort_witness.steps[..3].clone_from_slice(&witness.steps[..3]);
    let verified_abort = replay(&document, &encode_trace(&abort).unwrap(), None).unwrap();
    assert_eq!(verified_abort.witness, abort.witness.unwrap());
}

#[test]
fn a_serial_abort_does_not_establish_that_validation_rejected_a_stale_read() {
    let document = prepare(SOURCE).unwrap();
    let mut serialized = check(&document, "ReadValidated", "OfflineReadAbort", None).unwrap();
    assert_eq!(serialized.outcome, Outcome::Found);
    let trace = encode_trace(&serialized).unwrap();
    let witness = replay(&document, &trace, None).unwrap().witness;
    assert_eq!(
        witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["begin", "commit", "begin", "abort"]
    );
    let Value::Atom(worker) = &witness.steps[3].arguments[0].value else {
        panic!("expected a worker in the abort");
    };
    // All calls are legal, but the abort does not satisfy the stale-read query.
    serialized.selection.property = format!("StaleReadAbort{}", worker.name);
    let error = replay(&document, &encode_trace(&serialized).unwrap(), None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    assert_eq!(
        error.message,
        "witness endpoint does not establish the selected outcome"
    );
}

#[test]
fn the_two_policies_exercise_commits_and_exhaust_the_expected_graphs() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, states) in [("Snapshot", 13), ("ReadValidated", 14)] {
        let whole = check(&document, scenario, "WholeGraph", None).unwrap();
        assert_eq!(whole.outcome, Outcome::Holds);
        assert_eq!((whole.stats.states, whole.stats.named_edges), (states, 14));
        let commit = check(&document, scenario, "HasCommit", None).unwrap();
        assert_eq!(commit.outcome, Outcome::Found);
        let witness = replay(&document, &encode_trace(&commit).unwrap(), None)
            .unwrap()
            .witness;
        assert_eq!(witness.steps.len(), 2);
    }
    let concurrent = check(&document, "ReadValidated", "BothReading", None).unwrap();
    assert_eq!(concurrent.outcome, Outcome::Found);
    let witness = replay(&document, &encode_trace(&concurrent).unwrap(), None)
        .unwrap()
        .witness;
    assert_eq!(witness.steps.len(), 2);
}
