use model_workbench::{
    BehaviorPath, ContrastAssessment, ContrastOptions, ContrastStage, ContrastStatus, Outcome,
    assess_behavior_contrast, check, encode_trace, prepare, replay,
};

const SOURCE: &str = r"
model Schedule {
  enum Phase { Start, One, Two, End }
  const policy: Bool
  var phase: Phase
  var bad: Bool
  init { phase == Start and not bad }
  action one() when phase == Start { phase := One bad := policy }
  action two() when phase == One { phase := Two bad := false }
  action three() when phase == Two and not policy { phase := End bad := true }
  invariant Safe = not bad
  scenario A { bind policy = false }
  scenario B { bind policy = true }
  check Safe in A
  check Safe in B
}
";

#[test]
fn a_surviving_prefix_is_retained_across_recovery_and_blocking() {
    let document = prepare(SOURCE).unwrap();
    let report =
        assess_behavior_contrast(&document, "Safe", "A", "B", &Default::default()).unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    let Some(ContrastAssessment::Behavior(assessment)) = report.assessment else {
        panic!("expected projected schedule");
    };
    let BehaviorPath::Blocked(blocked) = assessment.path else {
        panic!("expected blocked call");
    };
    assert_eq!(
        (blocked.call, blocked.source_state, blocked.action.as_str()),
        (3, 2, "three")
    );
    assert_eq!(assessment.first_false, Some(1));
    assert_eq!(assessment.completed_steps, 2);
    assert_eq!(assessment.final_alternative_truth, Some(true));
    assert_eq!(assessment.first_difference.unwrap().state, 1);
    assert_eq!(assessment.first_truth_difference.unwrap().state, 1);
    let other = report.alternative.trace.unwrap();
    assert_eq!(other.replay().witness.steps.len(), 1);
    assert!(replay(&document, other.bytes(), None).is_ok());
}

#[test]
fn an_initial_rejection_still_runs_the_alternative() {
    let source = SOURCE.replace(
        "phase == Start and not bad",
        "phase == Start and bad == policy",
    );
    let document = prepare(&source).unwrap();
    let report =
        assess_behavior_contrast(&document, "Safe", "A", "B", &Default::default()).unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    let Some(ContrastAssessment::Behavior(assessment)) = report.assessment else {
        panic!("expected projected schedule");
    };
    assert!(matches!(assessment.path, BehaviorPath::InitialRejected));
    assert_eq!(assessment.final_alternative_truth, None);
    assert_eq!(
        report.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Violation
    );
    assert!(
        report
            .alternative
            .trace
            .unwrap()
            .replay()
            .witness
            .steps
            .is_empty()
    );
}

#[test]
fn a_supplied_invariant_trace_survives_budget_boundaries_without_searching_a() {
    let document = prepare(SOURCE).unwrap();
    let checked = check(&document, "A", "Safe", None).unwrap();
    let mut bytes = encode_trace(&checked).unwrap();
    bytes.push(b'\n');
    let run = |work_limit| {
        assess_behavior_contrast(
            &document,
            "Safe",
            "A",
            "B",
            &ContrastOptions {
                baseline_trace: Some(&bytes),
                work_limit,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let full = run(None);
    assert_eq!(full.status, ContrastStatus::Complete);
    assert!(full.work < 2_000, "bound the budget sweep");
    assert_eq!(full.baseline.trace.as_ref().unwrap().bytes(), bytes);
    assert_eq!(
        full.stages.first().unwrap().stage,
        ContrastStage::BaselineReplay
    );
    let mut cutoff_with_prefix = false;
    for limit in 0..=full.work + 1 {
        let partial = run(Some(limit));
        assert!(partial.baseline.check.is_none());
        assert!(partial.work <= limit);
        if limit < full.work {
            assert!(
                matches!(partial.status, ContrastStatus::Cutoff(_)),
                "{partial:?}"
            );
        } else {
            assert_eq!(partial.status, ContrastStatus::Complete);
        }
        if let Some(ContrastAssessment::Behavior(assessment)) = partial.assessment
            && matches!(assessment.path, BehaviorPath::Unfinished)
            && assessment.first_false == Some(1)
        {
            cutoff_with_prefix = true;
            assert!(partial.alternative.check.is_none());
        }
    }
    assert!(cutoff_with_prefix);
}
