use model_workbench::{
    ContrastAssessment, ContrastOptions, ContrastStatus, DiagnosticKind, FairnessKind, Lasso,
    Outcome, Step, Value, Witness, assess_behavior_contrast, check, encode_trace, prepare, replay,
};

const MODEL: &str = include_str!("../../../examples/outcome-inventory/service_desk_closure.model");

#[test]
fn shared_closure_does_not_make_the_retry_loop_equivalent() {
    let document = prepare(MODEL).unwrap();
    let property = "NextCustomerServed";
    let contrast = |baseline_trace| {
        assess_behavior_contrast(
            &document,
            property,
            "TryFirst",
            "Flexible",
            &ContrastOptions {
                baseline_trace,
                ..Default::default()
            },
        )
        .unwrap()
    };

    let shared = contrast(None);
    assert_eq!(shared.status, ContrastStatus::Complete);
    assert_eq!(
        shared
            .baseline
            .trace
            .as_ref()
            .unwrap()
            .replay()
            .witness
            .steps[0]
            .action,
        "closeDesk"
    );
    let Some(ContrastAssessment::Behavior(assessment)) = shared.assessment else {
        panic!("expected the closure assessment");
    };
    assert_eq!(assessment.disposition(), Some("survives"));
    assert_eq!(
        shared.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Violation
    );
    assert_eq!(
        shared.alternative.trace.unwrap().replay().witness.steps[0].action,
        "closeDesk"
    );

    // Hand-author the other recurrent execution. Ordinary replay validates
    // every edge and the loop under the restrictive policy before contrast.
    let mut alternative_loop = check(&document, "TryFirst", property, None).unwrap();
    let waiting = alternative_loop.witness.as_ref().unwrap().initial.clone();
    let mut trying = waiting.clone();
    trying
        .iter_mut()
        .find(|binding| binding.name == "phase")
        .unwrap()
        .value = Value::atom("DeskPhase", "TryingKey");
    alternative_loop.witness = Some(Witness {
        initial: waiting.clone(),
        steps: vec![
            Step {
                action: "receiveReplacement".into(),
                arguments: vec![],
                destination: trying,
            },
            Step {
                action: "tryReplacement".into(),
                arguments: vec![],
                destination: waiting,
            },
        ],
    });
    alternative_loop.lasso = Some(Lasso {
        grounding: vec![],
        trigger: 0,
        loop_start: 0,
    });
    let bytes = encode_trace(&alternative_loop).unwrap();
    let verified = replay(&document, &bytes, None).unwrap();
    assert_eq!(Some(verified.witness), alternative_loop.witness);
    let mut flexible = check(&document, "Flexible", property, None).unwrap();
    flexible.witness = alternative_loop.witness.take();
    flexible.lasso = alternative_loop.lasso.take();
    let flexible_bytes = encode_trace(&flexible).unwrap();
    let error = replay(&document, &flexible_bytes, None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    let distinguished = contrast(Some(&bytes));
    assert_eq!(distinguished.status, ContrastStatus::Complete);
    let Some(ContrastAssessment::Behavior(assessment)) = distinguished.assessment else {
        panic!("expected the retry loop assessment");
    };
    assert_eq!(assessment.disposition(), Some("excluded_by_fairness"));
    assert!(assessment.first_difference.is_none());
    let temporal = assessment.temporal.unwrap();
    assert_eq!(temporal.closed, Some(true));
    assert_eq!(temporal.trigger_truth, Some(true));
    assert!(temporal.first_response.is_none());
    let fairness = temporal.fairness.unwrap();
    let mut blockers = fairness
        .rules
        .iter()
        .enumerate()
        .filter(|(_, rule)| rule.rejects);
    let (index, blocker) = blockers.next().unwrap();
    assert!(blockers.next().is_none());
    let assumptions = distinguished.alternative.assumptions.unwrap();
    assert_eq!(fairness.rules.len(), assumptions.obligations.len());
    assert_eq!(assumptions.obligations[index].action, "deferRequest");
    assert_eq!(assumptions.obligations[index].kind, FairnessKind::Weak);
    assert_eq!(blocker.kind, FairnessKind::Weak);
    assert_eq!(blocker.enabled_count, 2);
    assert_eq!(blocker.satisfied_count, 0);
    assert_eq!(
        distinguished
            .alternative
            .check
            .unwrap()
            .result
            .unwrap()
            .outcome,
        Outcome::Violation
    );
    assert_eq!(
        distinguished
            .alternative
            .trace
            .unwrap()
            .replay()
            .witness
            .steps[0]
            .action,
        "closeDesk"
    );
}

#[test]
fn bounded_search_finds_the_retry_lasso_after_the_shared_closure() {
    use model_workbench::{
        SchedulePhase, TemporalDistinguishingOptions, TemporalScheduleFinding,
        find_distinguishing_lasso,
    };
    let document = prepare(MODEL).unwrap();
    let run = |limits| {
        find_distinguishing_lasso(
            &document,
            "NextCustomerServed",
            "TryFirst",
            "Flexible",
            limits,
        )
        .unwrap()
    };
    let limits = TemporalDistinguishingOptions {
        prefix_steps: 1,
        loop_steps: 2,
        ..Default::default()
    };
    let result = run(limits);
    assert!(result.shared_lassos > 0);
    let TemporalScheduleFinding::Distinguished(report) = result.finding else {
        panic!("expected the distinguishing retry loop");
    };
    let trace = report.baseline.trace.as_ref().unwrap();
    let replayed = replay(&document, trace.bytes(), None).unwrap();
    assert_eq!(
        replayed
            .witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["receiveReplacement", "tryReplacement"],
    );
    assert_eq!(
        report
            .alternative
            .check
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .outcome,
        Outcome::Violation
    );

    let short = run(TemporalDistinguishingOptions {
        loop_steps: 1,
        ..limits
    });
    assert!(matches!(
        short.finding,
        TemporalScheduleFinding::BoundsReached
    ));
    assert!(short.shared_lassos > 0);
    let exhausted = run(TemporalDistinguishingOptions {
        work_limit: result.search_work - 1,
        ..limits
    });
    assert!(matches!(
        exhausted.finding,
        TemporalScheduleFinding::Cutoff(SchedulePhase::Expansion)
    ));
    let no_replay = run(TemporalDistinguishingOptions {
        work_limit: result.search_work,
        ..limits
    });
    assert!(matches!(
        no_replay.finding,
        TemporalScheduleFinding::Cutoff(SchedulePhase::Verification)
    ));
    let assessment = report
        .stages
        .iter()
        .take_while(|stage| stage.stage != model_workbench::ContrastStage::AlternativeCheck)
        .map(|stage| stage.charged.unwrap())
        .sum::<u64>();
    let independent_cutoff = run(TemporalDistinguishingOptions {
        work_limit: result.search_work + assessment,
        ..limits
    });
    assert!(matches!(
        independent_cutoff.finding,
        TemporalScheduleFinding::Distinguished(verified)
            if matches!(verified.status, ContrastStatus::Cutoff(_))
                && verified.baseline.trace.is_some()
    ));
    let check_cutoff = run(TemporalDistinguishingOptions {
        work_limit: result.search_work + assessment + 1,
        ..limits
    });
    assert!(matches!(
        check_cutoff.finding,
        TemporalScheduleFinding::Distinguished(verified)
            if matches!(verified.status, ContrastStatus::Cutoff(_))
                && verified.alternative.check.is_some()
    ));
    let exact = run(TemporalDistinguishingOptions {
        work_limit: result.search_work + result.verification_charge,
        ..limits
    });
    assert!(
        matches!(exact.finding, TemporalScheduleFinding::Distinguished(verified) if verified.status == ContrastStatus::Complete)
    );
}

#[test]
fn a_valid_exclusion_preserves_an_independent_alternative_error() {
    let source = r"
model Branch {
  enum Phase { Waiting, Trapped, Done }
  const takePath: Bool
  const missing: Seq<Phase, 1>
  var phase: Phase
  init { phase == Waiting }
  action go() when takePath and phase == Waiting { phase := Trapped }
  action broken() when not takePath and phase == Waiting { phase := head(missing) }
  temporal Progress = always(phase != Done implies eventually(phase == Done))
  scenario Baseline {
    bind takePath = true
    bind missing = []
    assume weak_fair(go())
  }
  scenario Alternative extends Baseline { bind takePath = false }
  check Progress in Baseline
  check Progress in Alternative
}";
    let document = prepare(source).unwrap();
    let result = model_workbench::find_distinguishing_lasso(
        &document,
        "Progress",
        "Baseline",
        "Alternative",
        Default::default(),
    )
    .unwrap();
    let model_workbench::TemporalScheduleFinding::Distinguished(report) = result.finding else {
        panic!("expected the replayed baseline failure and blocked alternative");
    };
    assert!(report.baseline.trace.is_some());
    let Some(ContrastAssessment::Behavior(assessment)) = report.assessment else {
        panic!("missing alternative assessment");
    };
    assert_eq!(assessment.disposition(), Some("blocked"));
    let ContrastStatus::Error(error) = report.status else {
        panic!("expected the independent error");
    };
    assert_eq!(error.kind, DiagnosticKind::Evaluation);
    assert!(error.message.contains("EmptyHead"));
}
