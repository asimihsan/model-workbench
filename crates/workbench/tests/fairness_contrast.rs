use model_workbench::{
    ContrastAssessment, ContrastReport, ContrastSide, ContrastStage, ContrastStatus,
    DiagnosticKind, Document, Outcome, assess_fairness_contrast, check, encode_trace, prepare,
    replay,
};

#[path = "../examples/fairness_fixture/mod.rs"]
mod fixture;

const DELIVERY: &str = r"
model Delivery {
  sig Item
  const enabled: Bool
  var done: Bool
  init { not done }
  action deliver() when enabled and not done { done := true }
  temporal Progress = always((not done) implies eventually(done))
  scenario Free { scope Item = {a, b} }
  scenario Base extends Free { bind enabled = true }
  scenario Weak extends Base { assume weak_fair(deliver()) }
  scenario Different extends Base { bind enabled = false }
  scenario Reordered extends Base { scope Item = {b, a} }
  scenario Undeclared extends Base {}
  check Progress in Free
  check Progress in Base expect holds
  check Progress in Weak
  check Progress in Different
  check Progress in Reordered
}
";

fn contrast(document: &Document, property: &str, a: &str, b: &str) -> ContrastReport {
    let report = assess_fairness_contrast(document, property, a, b, None).unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    report
}

fn outcome(side: &ContrastSide) -> Outcome {
    side.check
        .as_ref()
        .unwrap()
        .result
        .as_ref()
        .unwrap()
        .outcome
}

fn check_original(document: &Document, property: &str, side: &ContrastSide) {
    let ordinary = check(document, &side.scenario, property, None).unwrap();
    let observed = side.check.as_ref().unwrap().result.as_ref().unwrap();
    assert_eq!(ordinary.outcome, observed.outcome);
    assert_eq!(ordinary.stats, observed.stats);
    assert_eq!(ordinary.expectation, observed.expectation);
    if ordinary.outcome == Outcome::Violation {
        let verified = side.trace.as_ref().unwrap();
        assert_eq!(verified.bytes(), encode_trace(&ordinary).unwrap());
        let replayed = replay(document, verified.bytes(), None).unwrap();
        assert_eq!(replayed.selection, ordinary.selection);
        assert_eq!(replayed.witness, ordinary.witness.unwrap());
        assert_eq!(replayed.lasso, ordinary.lasso);
    }
}

fn blockers(report: &ContrastReport) -> Vec<&str> {
    let Some(ContrastAssessment::Lasso(assessment)) = &report.assessment else {
        panic!("missing loop assessment");
    };
    let inspection = report.alternative.assumptions.as_ref().unwrap();
    let raw = inspection
        .groups
        .iter()
        .flat_map(|group| &group.obligation_indices);
    assessment
        .rules
        .iter()
        .zip(raw)
        .filter(|(rule, _)| rule.rejects)
        .map(|(_, &index)| inspection.obligations[index].action.as_str())
        .collect()
}

#[test]
fn fairness_contrast_is_directional_and_searches_b_independently() {
    let document = prepare(fixture::FAIR_LOCK).unwrap();
    let property = "NoStarvation";
    let excludes = contrast(&document, property, "Weak", "Strong");
    assert_eq!(blockers(&excludes), ["acquire"]);
    assert_eq!(outcome(&excludes.alternative), Outcome::Holds);
    check_original(&document, property, &excludes.baseline);
    check_original(&document, property, &excludes.alternative);

    let survives = contrast(&document, property, "Weak", "Weak");
    assert!(blockers(&survives).is_empty());
    assert_eq!(outcome(&survives.alternative), Outcome::Violation);
    check_original(&document, property, &survives.alternative);

    let reversed = contrast(&document, property, "Strong", "Weak");
    assert!(matches!(
        reversed.assessment,
        Some(ContrastAssessment::NoBaselineViolation)
    ));
    assert!(reversed.baseline.trace.is_none());
    assert_eq!(outcome(&reversed.alternative), Outcome::Violation);
    check_original(&document, property, &reversed.alternative);
}

#[test]
fn a_new_rule_can_exclude_the_baseline_without_eliminating_all_failures() {
    let recipe = prepare(include_str!(
        "../../../examples/recipe-labels/recipe_labels.model"
    ))
    .unwrap();
    let report = contrast(
        &recipe,
        "BufferedLabelAppears",
        "BufferLabel",
        "RecipeArrives",
    );
    assert_eq!(blockers(&report), ["receiveEdition"]);
    assert_eq!(outcome(&report.alternative), Outcome::Holds);

    let (shop, _) = fixture::print_shop();
    let document = prepare(&shop).unwrap();
    for (setting, expected) in [
        ("SensitivityGround1", Outcome::Violation),
        ("SensitivityGround9", Outcome::Holds),
    ] {
        let report = contrast(
            &document,
            fixture::PRINT_PROPERTY,
            "SensitivityGround0",
            setting,
        );
        assert!(matches!(
            report.assessment,
            Some(ContrastAssessment::Lasso(_))
        ));
        assert_eq!(outcome(&report.alternative), expected);
        check_original(&document, fixture::PRINT_PROPERTY, &report.alternative);
    }
}

#[test]
fn invalid_pairs_fail_preflight_at_zero_budget() {
    let document = prepare(DELIVERY).unwrap();
    for scenario in ["Free", "Different", "Reordered", "Undeclared", "Unknown"] {
        let error =
            assess_fairness_contrast(&document, "Progress", "Base", scenario, Some(0)).unwrap_err();
        assert!(matches!(
            error.kind,
            DiagnosticKind::Input | DiagnosticKind::Unsupported
        ));
    }
}

#[test]
fn every_work_prefix_preserves_completed_stages() {
    let document = prepare(DELIVERY).unwrap();
    for alternative in ["Base", "Weak"] {
        let property = "Progress";
        let full = contrast(&document, property, "Base", alternative);
        assert_ne!(
            full.baseline
                .check
                .as_ref()
                .unwrap()
                .result
                .as_ref()
                .unwrap()
                .outcome,
            Outcome::Holds
        );
        assert!(full.work < 2_000, "bound the prefix sweep");
        let mut cumulative = 0;
        let boundaries: Vec<_> = full
            .stages
            .iter()
            .map(|row| {
                cumulative += row.charged.unwrap();
                (row.stage, cumulative)
            })
            .collect();
        for limit in 0..=full.work + 1 {
            let partial =
                assess_fairness_contrast(&document, property, "Base", alternative, Some(limit))
                    .unwrap();
            assert!(partial.work <= limit);
            if limit >= full.work {
                assert_eq!(partial.status, ContrastStatus::Complete);
            } else {
                assert!(
                    matches!(partial.status, ContrastStatus::Cutoff(_)),
                    "{partial:?}"
                );
            }
            let finished = |stage| {
                boundaries
                    .iter()
                    .any(|&(candidate, end)| candidate == stage && end <= limit)
            };
            assert_eq!(
                partial.baseline.trace.is_some(),
                finished(ContrastStage::BaselineReplay)
            );
            assert_eq!(
                partial.baseline.assumptions.is_some(),
                finished(ContrastStage::BaselineAssumptions)
            );
            assert_eq!(
                partial.alternative.assumptions.is_some(),
                finished(ContrastStage::AlternativeAssumptions)
            );
            assert_eq!(
                partial.assessment.is_some(),
                finished(ContrastStage::Assessment)
            );
            assert_eq!(
                partial.alternative.trace.is_some(),
                finished(ContrastStage::AlternativeReplay)
            );
            if partial.assessment.is_some() {
                assert_eq!(blockers(&partial), blockers(&full));
            }
            if finished(ContrastStage::AlternativeCheck) {
                assert_eq!(outcome(&partial.alternative), outcome(&full.alternative));
            }
            let mut before = 0;
            for &(stage, end) in &boundaries {
                if before < limit && limit < end {
                    let last = partial.stages.last().unwrap();
                    assert_eq!(last.stage, stage);
                    let hidden = matches!(
                        stage,
                        ContrastStage::BaselineReplay
                            | ContrastStage::AlternativeReplay
                            | ContrastStage::BaselineAssumptions
                            | ContrastStage::AlternativeAssumptions
                    );
                    if hidden {
                        assert_eq!(last.charged, None);
                        assert_eq!(partial.work, before);
                    } else {
                        assert!(last.charged.is_some());
                    }
                }
                before = end;
            }
        }
    }
}
