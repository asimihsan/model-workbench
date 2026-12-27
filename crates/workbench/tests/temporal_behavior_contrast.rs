use model_workbench::{
    BehaviorAssessment, ContrastAssessment, ContrastOptions, ContrastStatus, Document, Outcome,
    STUTTER_ACTION, assess_behavior_contrast, check, encode_trace, prepare, replay,
};

const DELIVERY: &str = include_str!("../../../examples/delivery-policy/delivery.model");

fn assessed(report: &model_workbench::ContrastReport) -> &BehaviorAssessment {
    let Some(ContrastAssessment::Behavior(assessment)) = &report.assessment else {
        panic!("expected a projected lasso");
    };
    assessment
}

fn trace(document: &Document, scenario: &str, property: &str) -> Vec<u8> {
    encode_trace(&check(document, scenario, property, None).unwrap()).unwrap()
}

#[test]
fn the_same_original_loop_is_excluded_by_two_policies_with_different_verdicts() {
    let document = prepare(DELIVERY).unwrap();
    let selected = trace(&document, "Fifo", "Delivered");
    for (alternative, verdict) in [
        ("Bypass", Outcome::Holds),
        ("BypassAndLoss", Outcome::Violation),
    ] {
        let report = assess_behavior_contrast(
            &document,
            "Delivered",
            "Fifo",
            alternative,
            &ContrastOptions {
                baseline_trace: Some(&selected),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report.status, ContrastStatus::Complete);
        assert_eq!(report.baseline.trace.as_ref().unwrap().bytes(), selected);
        assert!(report.baseline.check.is_none());
        assert!(report.fairness_changes.as_ref().unwrap().added.is_empty());
        let assessment = assessed(&report);
        assert_eq!(assessment.disposition(), Some("excluded_by_fairness"));
        let loop_ = assessment.temporal.as_ref().unwrap();
        assert_eq!(loop_.closed, Some(true));
        assert_eq!(loop_.trigger_truth, Some(true));
        assert_eq!(loop_.first_response, None);
        let rules = &loop_.fairness.as_ref().unwrap().rules;
        assert_eq!(rules.len(), 1);
        assert!(rules[0].rejects);
        assert_eq!((rules[0].enabled_count, rules[0].satisfied_count), (1, 0));
        assert_eq!(
            report.alternative.check.unwrap().result.unwrap().outcome,
            verdict
        );
        if verdict == Outcome::Violation {
            let other = report.alternative.trace.unwrap();
            assert!(
                other
                    .replay()
                    .witness
                    .steps
                    .iter()
                    .any(|step| step.action == "lose")
            );
            assert_eq!(other.replay().lasso.as_ref().unwrap().trigger, 0);
            assert!(replay(&document, other.bytes(), None).is_ok());
        }
    }
}

#[test]
fn a_projected_surviving_lasso_strictly_replays_under_changed_bindings() {
    let source = DELIVERY.replace(
        "  check Delivered in Fifo",
        "  scenario LossOnly extends Fifo { bind allowLoss = true }\n  check Delivered in LossOnly\n  check Delivered in Fifo",
    );
    let document = prepare(&source).unwrap();
    let report = assess_behavior_contrast(
        &document,
        "Delivered",
        "Fifo",
        "LossOnly",
        &Default::default(),
    )
    .unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    assert_eq!(assessed(&report).disposition(), Some("survives"));
    let baseline = report.baseline.trace.unwrap();
    let mut alternative = report.alternative.check.unwrap().result.unwrap();
    alternative.witness = Some(baseline.replay().witness.clone());
    alternative.lasso.clone_from(&baseline.replay().lasso);
    assert!(replay(&document, &encode_trace(&alternative).unwrap(), None).is_ok());
}

#[test]
fn open_loop_keeps_a_response_at_its_new_final_state() {
    let source = r"
model ProjectedPoll {
  const toggle: Bool
  var ready: Bool
  var flag: Bool
  init { not ready and not flag }
  action setFlag() when true { flag := toggle }
  action poll() when true { ready := if toggle then not ready else ready }
  temporal Progress = always(true implies eventually(ready))
  scenario A { bind toggle = false }
  scenario B { bind toggle = true }
  check Progress in A
  check Progress in B
}
";
    let document = prepare(source).unwrap();
    let mut selected = check(&document, "A", "Progress", None).unwrap();
    let steps = &mut selected.witness.as_mut().unwrap().steps;
    assert_eq!(steps.len(), 1);
    assert!(matches!(
        steps[0].action.as_str(),
        STUTTER_ACTION | "poll" | "setFlag"
    ));
    steps[0].action = "poll".into();
    let mut prefix = steps[0].clone();
    prefix.action = "setFlag".into();
    steps.insert(0, prefix);
    selected.lasso.as_mut().unwrap().loop_start = 1;
    let bytes = encode_trace(&selected).unwrap();
    assert!(replay(&document, &bytes, None).is_ok());
    let report = assess_behavior_contrast(
        &document,
        "Progress",
        "A",
        "B",
        &ContrastOptions {
            baseline_trace: Some(&bytes),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    let assessment = assessed(&report);
    assert_eq!(assessment.disposition(), Some("loop_open"));
    let first = assessment.first_difference.as_ref().unwrap();
    assert_eq!(first.state, 1);
    assert_eq!(first.changes[0].name, "flag");
    let evidence = assessment.temporal.as_ref().unwrap();
    assert_eq!(evidence.closed, Some(false));
    assert_eq!(evidence.first_response, Some(2));
    let difference = evidence.closure_difference.as_ref().unwrap();
    assert_eq!(difference.state, 2);
    assert_eq!(difference.total_changed, 1);
    assert_eq!(difference.changes[0].name, "ready");
    assert!(evidence.fairness.is_none());
}

#[test]
fn absent_trigger_precedes_observed_response_and_unfairness() {
    let source = DELIVERY.replace(
        "always((status == Pending) implies eventually(status == Done))",
        "always((not allowBypass) implies eventually(allowBypass or status == Done))",
    );
    let document = prepare(&source).unwrap();
    let report = assess_behavior_contrast(
        &document,
        "Delivered",
        "Fifo",
        "Bypass",
        &Default::default(),
    )
    .unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    let assessment = assessed(&report);
    assert_eq!(assessment.disposition(), Some("trigger_absent"));
    let evidence = assessment.temporal.as_ref().unwrap();
    assert_eq!(evidence.closed, Some(true));
    assert_eq!(evidence.trigger_truth, Some(false));
    assert_eq!(evidence.first_response, Some(0));
    assert!(evidence.fairness.as_ref().unwrap().rules[0].rejects);
}

#[test]
fn a_cutoff_during_projected_fairness_retains_the_completed_loop() {
    let document = prepare(DELIVERY).unwrap();
    let selected = trace(&document, "Fifo", "Delivered");
    let run = |work_limit| {
        assess_behavior_contrast(
            &document,
            "Delivered",
            "Fifo",
            "Bypass",
            &ContrastOptions {
                baseline_trace: Some(&selected),
                work_limit,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let full = run(None);
    assert!(full.work < 2_000);
    let mut observed = false;
    for limit in 0..full.work {
        let report = run(Some(limit));
        assert!(report.work <= limit);
        assert!(matches!(report.status, ContrastStatus::Cutoff(_)));
        if let Some(ContrastAssessment::Behavior(assessment)) = &report.assessment
            && let Some(loop_) = &assessment.temporal
            && loop_.closed == Some(true)
            && loop_.fairness.is_none()
        {
            assert_eq!(assessment.disposition(), None);
            assert_eq!(loop_.trigger_truth, Some(true));
            assert!(report.alternative.check.is_none());
            observed = true;
        }
    }
    assert!(observed, "cutoff inside closed-loop fairness stage");
}

#[test]
fn a_response_at_a_true_trigger_takes_precedence_over_unfairness() {
    let source = DELIVERY
        .replace(
            "always((status == Pending) implies eventually(status == Done))",
            "always((status == Pending) implies eventually(allowBypass or status == Done))",
        )
        .replace(
            "  action lose()",
            "  action unused() where { false }\n\n  action lose()",
        );
    let document = prepare(&source).unwrap();
    let report = assess_behavior_contrast(
        &document,
        "Delivered",
        "Fifo",
        "Bypass",
        &Default::default(),
    )
    .unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    let assessment = assessed(&report);
    assert_eq!(assessment.disposition(), Some("response_seen"));
    let evidence = assessment.temporal.as_ref().unwrap();
    assert_eq!(evidence.trigger_truth, Some(true));
    assert_eq!(evidence.first_response, Some(0));
    assert!(evidence.fairness.as_ref().unwrap().rules[0].rejects);
}

#[test]
fn a_scheduled_relation_retains_the_guarded_prefix_and_reports_capability() {
    let document = prepare(include_str!("../../../examples/fair-lock/fair_lock.model")).unwrap();
    let report = assess_behavior_contrast(
        &document,
        "NoStarvation",
        "Weak",
        "Strong",
        &Default::default(),
    )
    .unwrap();
    assert!(matches!(&report.status, ContrastStatus::Error(error)
        if error.kind == model_workbench::DiagnosticKind::Unsupported
           && error.message.contains("unsupported_relation")));
    let assessment = assessed(&report);
    let verified = report.baseline.trace.as_ref().unwrap().replay();
    let first_relation = verified
        .witness
        .steps
        .iter()
        .position(|step| step.action == "acquire")
        .unwrap();
    assert_eq!(assessment.completed_steps, first_relation);
    assert!(assessment.completed_steps > 0);
    assert_eq!(assessment.disposition(), None);
    assert!(report.alternative.check.is_none());
}
