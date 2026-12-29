// SPDX-License-Identifier: MPL-2.0

use model_workbench::{
    BehaviorPath, ContrastAssessment, ContrastOptions, ContrastStatus, Document, Lasso, Outcome,
    Step, Value, assess_behavior_contrast, assess_fairness_contrast_with_options, check,
    encode_trace, prepare, replay,
};

const SOURCE: &str = include_str!("../../../examples/retry-backlog/retry_backlog.model");
const PROPERTY: &str = "FreshCompletes";
const SHARED: &str = "SharedCapacity";

fn selected_loop(document: &Document) -> Vec<u8> {
    let mut report = check(document, SHARED, PROPERTY, None).unwrap();
    let witness = report.witness.as_mut().unwrap();
    let mut full = witness.initial.clone();
    full.iter_mut()
        .find(|binding| binding.name == "cleared")
        .unwrap()
        .value = Value::Bool(true);
    let mut partial = full.clone();
    let Value::Seq(queue) = &mut partial
        .iter_mut()
        .find(|binding| binding.name == "queue")
        .unwrap()
        .value
    else {
        panic!("expected a sequence");
    };
    assert_eq!(queue.len(), 2);
    queue.remove(0);
    witness.steps = [
        ("clearOverload", &full),
        ("admit", &full),
        ("serve", &partial),
        ("enqueueRetry", &full),
    ]
    .into_iter()
    .map(|(action, destination)| Step {
        action: action.into(),
        arguments: Vec::new(),
        destination: destination.clone(),
    })
    .collect();
    report.lasso = Some(Lasso {
        grounding: Vec::new(),
        trigger: 1,
        loop_start: 1,
    });
    let trace = encode_trace(&report).unwrap();
    replay(document, &trace, None).unwrap();
    trace
}

#[test]
fn scheduling_and_admission_exclude_the_same_replayed_retry_loop() {
    let document = prepare(SOURCE).unwrap();
    let trace = selected_loop(&document);
    let options = ContrastOptions {
        baseline_trace: Some(&trace),
        ..Default::default()
    };

    let fairness = assess_fairness_contrast_with_options(
        &document,
        PROPERTY,
        SHARED,
        "StrongAdmission",
        &options,
    )
    .unwrap();
    assert_eq!(fairness.status, ContrastStatus::Complete);
    assert_eq!(fairness.baseline.trace.as_ref().unwrap().bytes(), trace);
    assert_eq!(
        fairness.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Holds
    );
    let Some(ContrastAssessment::Lasso(assessment)) = fairness.assessment else {
        panic!("expected a fairness assessment");
    };
    let rules: Vec<_> = assessment
        .rules
        .iter()
        .map(|rule| (rule.enabled_count, rule.satisfied_count, rule.rejects))
        .collect();
    // The full-queue admission call is a no-op. Admission is enabled only
    // at the partial queue, where its changing successor leaves the loop.
    assert_eq!(rules, [(3, 1, false), (1, 0, true)]);

    let behavior =
        assess_behavior_contrast(&document, PROPERTY, SHARED, "ReservedCapacity", &options)
            .unwrap();
    assert_eq!(behavior.status, ContrastStatus::Complete);
    assert_eq!(behavior.baseline.trace.as_ref().unwrap().bytes(), trace);
    assert_eq!(
        behavior.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Holds
    );
    let Some(ContrastAssessment::Behavior(assessment)) = behavior.assessment else {
        panic!("expected a behavior assessment");
    };
    assert_eq!(assessment.disposition(), Some("blocked"));
    assert_eq!(assessment.completed_steps, 3);
    let BehaviorPath::Blocked(blocked) = &assessment.path else {
        panic!("expected the retry to be blocked");
    };
    assert_eq!(blocked.call, 4);
    assert_eq!(blocked.source_state, 3);
    assert_eq!(blocked.action, "enqueueRetry");

    // The independent oracle enumerates both complete graphs.
    for (scenario, edges) in [(SHARED, 16), ("ReservedCapacity", 15)] {
        let complete = check(&document, scenario, "CompletionRequiresAdmission", None).unwrap();
        assert_eq!(complete.outcome, Outcome::Holds);
        assert_eq!(
            (complete.stats.states, complete.stats.named_edges),
            (10, edges)
        );
    }
}

#[test]
fn admission_safety_can_hold_without_any_completed_request() {
    let assignment = "completed := completed or head(queue) == Fresh";
    assert_eq!(SOURCE.matches(assignment).count(), 1);
    let broken = SOURCE.replace(assignment, "completed := completed");
    for (source, reachability, progress) in [
        (SOURCE, Outcome::Found, Outcome::Holds),
        (broken.as_str(), Outcome::Unreachable, Outcome::Violation),
    ] {
        let document = prepare(source).unwrap();
        for (property, expected) in [
            ("CompletionRequiresAdmission", Outcome::Holds),
            ("FreshCompleted", reachability),
            (PROPERTY, progress),
        ] {
            let report = check(&document, "ReservedCapacity", property, None).unwrap();
            assert_eq!(report.outcome, expected, "{property}");
            if matches!(expected, Outcome::Found | Outcome::Violation) {
                let trace = encode_trace(&report).unwrap();
                replay(&document, &trace, None).unwrap();
            }
        }
    }
}
