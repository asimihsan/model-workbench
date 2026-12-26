use model_workbench::{
    BehaviorPath, ContrastAssessment, ContrastOptions, ContrastStage, ContrastStatus, Outcome,
    assess_behavior_contrast, check, encode_trace, prepare, replay,
};

const SOURCE: &str = include_str!("fixtures/behavior-contrast-prefix.model");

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
    let difference = assessment.first_difference.unwrap();
    assert_eq!(difference.state, 1);
    let verified_baseline = report.baseline.trace.unwrap();
    let baseline = &verified_baseline.replay().witness;
    let mut first = baseline.steps[0].clone();
    for change in difference.changes {
        let binding = first
            .destination
            .iter_mut()
            .find(|binding| binding.name == change.name)
            .unwrap();
        assert_eq!(binding.value, change.baseline);
        binding.value = change.alternative;
    }
    let projected = model_workbench::Witness {
        initial: baseline.initial.clone(),
        steps: vec![first],
    };
    assert_eq!(assessment.first_truth_difference.unwrap().state, 1);
    let other = report.alternative.trace.unwrap();
    assert_eq!(other.replay().witness, projected);
    let mut independent = check(&document, "B", "Safe", None).unwrap();
    independent.witness = Some(projected.clone());
    let verified = replay(&document, &encode_trace(&independent).unwrap(), None).unwrap();
    assert_eq!(verified.witness, projected);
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

#[test]
fn strict_endpoint_replay_does_not_hide_an_intermediate_baseline_error() {
    let source = SOURCE
        .replace("var bad: Bool", "var bad: Bool\n  var q: Seq<Bool, 1>")
        .replace("phase == Start and not bad", "phase == Start and not bad and q == []")
        .replace("invariant Safe = not bad", "invariant Endpoint = not bad\n  invariant Safe = if not policy and phase == One then head(q) else not bad")
        .replace("check Safe in A", "check Safe in A\n  check Endpoint in A");
    let document = prepare(&source).unwrap();
    let mut endpoint = check(&document, "A", "Endpoint", None).unwrap();
    endpoint.selection.property = "Safe".into();
    let bytes = encode_trace(&endpoint).unwrap();
    assert!(replay(&document, &bytes, None).is_ok());
    let report = assess_behavior_contrast(
        &document,
        "Safe",
        "A",
        "B",
        &ContrastOptions {
            baseline_trace: Some(&bytes),
            ..Default::default()
        },
    )
    .unwrap();
    let ContrastStatus::Error(error) = report.status else {
        panic!("expected intermediate baseline error");
    };
    assert!(error.message.contains("EmptyHead"), "{error}");
    let Some(ContrastAssessment::Behavior(assessment)) = report.assessment else {
        panic!("expected partial assessment");
    };
    assert_eq!(assessment.completed_steps, 0);
    assert_eq!(assessment.final_baseline_truth, Some(true));
    assert_eq!(assessment.final_alternative_truth, Some(true));
    assert!(report.baseline.trace.is_some());
    assert!(report.alternative.check.is_none());
}

#[test]
fn diagram_shows_verified_values_and_marks_the_unshared_suffix() {
    let document = prepare(SOURCE).unwrap();
    let report =
        assess_behavior_contrast(&document, "Safe", "A", "B", &Default::default()).unwrap();
    let diagram = model_workbench::behavior_mermaid(
        &report,
        &model_workbench::MermaidOptions {
            caption: Some("Compare checkpoints".to_owned()),
            style: model_workbench::DiagramStyle {
                variables: [("bad".to_owned(), "Needs repair".to_owned())].into(),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    assert!(diagram.contains("Compare checkpoints"));
    assert!(diagram.contains("This diagram shows one schedule."));
    assert!(diagram.contains("First state difference at 1"));
    assert!(diagram.contains("A bad=false (Needs repair: false)"));
    assert!(diagram.contains("B bad=true (Needs repair: true)"));
    assert!(diagram.contains("B cannot take this call"));
    assert!(
        diagram
            .replace("<br/>", " ")
            .contains("False guard: phase == Two and not policy")
    );
    assert!(diagram.contains("Remaining calls show the baseline<br/>only"));
    assert_eq!(diagram.matches("->>").count(), 3);
}

#[test]
fn diagram_rejects_oversized_captions_and_participant_lists() {
    use model_workbench::{DiagnosticKind, MermaidOptions, behavior_mermaid};

    let document = prepare(SOURCE).unwrap();
    let report =
        assess_behavior_contrast(&document, "Safe", "A", "B", &Default::default()).unwrap();
    let mut options = MermaidOptions {
        caption: Some("a".repeat(4096)),
        ..Default::default()
    };
    assert!(behavior_mermaid(&report, &options).is_ok());
    options.caption.as_mut().unwrap().push('a');
    assert_eq!(
        behavior_mermaid(&report, &options).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
    options.caption = None;
    options.style.participants = (0..129).map(|index| format!("p{index}")).collect();
    assert_eq!(
        behavior_mermaid(&report, &options).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
}

#[test]
fn diagram_marks_the_first_difference_after_the_final_shared_call() {
    let source = SOURCE
        .replace("bad := policy", "bad := false")
        .replace("phase == Two and not policy", "phase == Two")
        .replace("phase := End bad := true", "phase := End bad := not policy");
    let report = assess_behavior_contrast(
        &prepare(&source).unwrap(),
        "Safe",
        "A",
        "B",
        &Default::default(),
    )
    .unwrap();
    let diagram = model_workbench::behavior_mermaid(&report, &Default::default()).unwrap();
    assert_eq!(diagram.matches("->>").count(), 3);
    assert!(
        diagram.find("3. three()").unwrap() < diagram.find("First state difference at 3").unwrap()
    );
    assert!(diagram.contains("A bad=true"));
    assert!(diagram.contains("B bad=false"));
    assert!(!diagram.contains("baseline only"));
}
