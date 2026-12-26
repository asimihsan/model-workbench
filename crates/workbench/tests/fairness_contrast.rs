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

const PROVENANCE: &str = r"
model Delivery {
  sig Client
  sig Empty
  var done: Bool
  init { not done }
  action deliver(c: Client) when c == a and not done { done := true }
  temporal Progress = always(true implies eventually(done))
  scenario Base {
    scope Client = {a, b}
    scope Empty = exactly 0
  }
  scenario Parent extends Base {
    // β makes a character count differ from a byte offset.
    assume ParentRule: all c in Client: weak_fair(deliver(c))
    assume EmptyRule: all x in Empty: weak_fair(deliver(a))
  }
  scenario Child extends Parent {
    assume Copies: all c in Client: weak_fair(deliver(a))
    assume StrongRule: strong_fair(deliver(a))
  }
  scenario Relabeled extends Parent {
    assume StrongAgain: strong_fair(deliver(a))
    assume CopiedAgain: all c in Client: weak_fair(deliver(a))
  }
  check Progress in Base
  check Progress in Child
  check Progress in Relabeled
}
";

#[test]
fn distinct_blockers_keep_all_origins_and_typed_changes() {
    use model_workbench::{ContrastRuleOrigin, FairnessKind};
    let document = prepare(PROVENANCE).unwrap();
    let result = contrast(&document, "Progress", "Base", "Child");
    let alternative = result.alternative.assumptions.as_ref().unwrap();
    let changes = result.fairness_changes.as_ref().unwrap();
    assert_eq!(changes.added, [0, 1, 2]);
    assert!(changes.removed.is_empty());
    assert_eq!(alternative.groups[1].label(), Some("EmptyRule"));
    assert!(alternative.groups[1].obligation_indices.is_empty());
    let Some(ContrastAssessment::Lasso(assessment)) = &result.assessment else {
        panic!("missing assessment")
    };
    assert_eq!(assessment.rules.len(), 5);
    let evidence = result.rule_evidence.as_ref().unwrap();
    assert_eq!(evidence.len(), 3);
    assert_eq!(
        evidence[0].origins,
        [
            ContrastRuleOrigin {
                group: 0,
                occurrences: 1
            },
            ContrastRuleOrigin {
                group: 2,
                occurrences: 2
            },
        ]
    );
    assert_eq!(evidence[2].first_raw, 4);
    assert_eq!(alternative.obligations[0].kind, FairnessKind::Weak);
    assert_eq!(alternative.obligations[2].kind, FairnessKind::Strong);
    assert_eq!(
        alternative.obligations[0].arguments,
        alternative.obligations[2].arguments
    );
    assert!(assessment.rules[evidence[0].first_raw].rejects);
    assert!(!assessment.rules[evidence[1].first_raw].rejects);
    assert!(assessment.rules[evidence[2].first_raw].rejects);
    assert_eq!(
        &PROVENANCE[alternative.groups[0].span.clone()],
        "assume ParentRule: all c in Client: weak_fair(deliver(c))"
    );
    assert_eq!(outcome(&result.alternative), Outcome::Holds);
    let relabel = contrast(&document, "Progress", "Child", "Relabeled");
    let changes = relabel.fairness_changes.unwrap();
    assert!(changes.added.is_empty() && changes.removed.is_empty());
}

#[test]
fn inspection_limit_is_distinct_from_sample_truncation() {
    for extra in ["", "assume weak_fair(skip())"] {
        let document = prepare(&format!(
            r"
model Bounded {{
  sig Client
  var done: Bool
  init {{ not done }}
  action skip() when true {{ done := done }}
  temporal Progress = always(true implies eventually(done))
  scenario A {{ scope Client = exactly 4096 }}
  scenario B extends A {{
    assume all c in Client: weak_fair(skip())
    {extra}
  }}
  check Progress in A
  check Progress in B
}}
"
        ))
        .unwrap();
        let result = assess_fairness_contrast(&document, "Progress", "A", "B", None).unwrap();
        assert!(result.baseline.trace.is_some());
        if extra.is_empty() {
            assert_eq!(result.status, ContrastStatus::Complete);
            assert_eq!(
                result.rule_evidence.unwrap()[0].origins[0].occurrences,
                4096
            );
        } else {
            assert!(matches!(result.status, ContrastStatus::Cutoff(Some(_))));
            assert!(result.assessment.is_none());
            assert!(result.alternative.check.is_none());
        }
    }
}

fn delivery_pin(enabled: model_workbench::Value) -> model_workbench::Instance {
    model_workbench::Instance {
        scope: [("Item".into(), vec!["a".into(), "b".into()])].into(),
        bindings: vec![model_workbench::Binding {
            name: "enabled".into(),
            value: enabled,
        }],
    }
}

#[test]
fn a_shared_pin_accepts_different_fixed_masks_and_suppresses_expectations() {
    use model_workbench::{ContrastOptions, Value, assess_fairness_contrast_with_options};
    let document = prepare(&DELIVERY.replace(
        "check Progress in Weak",
        "check Progress in Weak expect violation",
    ))
    .unwrap();
    let pin = delivery_pin(Value::Bool(true));
    let report = assess_fairness_contrast_with_options(
        &document,
        "Progress",
        "Free",
        "Weak",
        &ContrastOptions {
            instance: Some(&pin),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    assert_eq!(report.instance.as_ref(), Some(&pin));
    assert_eq!(outcome(&report.baseline), Outcome::Violation);
    assert_eq!(outcome(&report.alternative), Outcome::Holds);
    assert_eq!(blockers(&report), ["deliver"]);
    assert_eq!(
        report.baseline.trace.as_ref().unwrap().replay().instance,
        pin
    );
    assert_eq!(report.alternative.assumptions.unwrap().instance, pin);
    let alternative = report.alternative.check.unwrap().result.unwrap();
    assert!(alternative.expectation.is_none());
    assert_eq!(alternative.selection.bindings, pin.bindings);
}

#[test]
fn pinned_preflight_checks_shape_at_zero_and_leaves_facts_to_search() {
    use model_workbench::{Atom, ContrastOptions, Value, assess_fairness_contrast_with_options};
    let document = prepare(DELIVERY).unwrap();
    let good = delivery_pin(Value::Bool(true));
    let wrong_sort = delivery_pin(Value::Atom(Atom {
        sort: "Item".into(),
        name: "a".into(),
    }));
    let mut missing = good.clone();
    missing.bindings.clear();
    for (alternative, instance) in [
        ("Free", &wrong_sort),
        ("Free", &missing),
        ("Reordered", &good),
        ("Different", &good),
        ("Undeclared", &good),
    ] {
        let error = assess_fairness_contrast_with_options(
            &document,
            "Progress",
            "Free",
            alternative,
            &ContrastOptions {
                instance: Some(instance),
                work_limit: Some(0),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input, "{alternative}: {error}");
    }

    let document = prepare(&DELIVERY.replace(
        "  var done: Bool",
        "  fact Allowed = enabled\n  var done: Bool",
    ))
    .unwrap();
    let denied = delivery_pin(Value::Bool(false));
    let contrast = |limit| {
        assess_fairness_contrast_with_options(
            &document,
            "Progress",
            "Free",
            "Free",
            &ContrastOptions {
                instance: Some(&denied),
                work_limit: limit,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let zero = contrast(Some(0));
    assert_eq!(zero.status, ContrastStatus::Cutoff(None));
    assert!(zero.stages.is_empty());
    let denied = contrast(None);
    assert!(
        matches!(denied.status, ContrastStatus::Error(ref error) if error.kind == DiagnosticKind::NoInstance)
    );
    assert_eq!(denied.stages.len(), 1);
    assert!(denied.work > 0);
    assert!(denied.alternative.check.is_none());
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(16))]
    #[test]
    fn supplied_lasso_preserves_bytes_and_skips_search(
        prefix in "[ \t\r\n]{0,32}",
        suffix in "[ \t\r\n]{0,32}",
    ) {
        use model_workbench::{ContrastOptions, ContrastOrigin, assess_fairness_contrast_with_options};

        let document = prepare(DELIVERY).unwrap();
        let generated = contrast(&document, "Progress", "Base", "Weak");
        let original = generated.baseline.trace.unwrap();
        let mut bytes = prefix.into_bytes();
        bytes.extend_from_slice(original.bytes());
        bytes.extend_from_slice(suffix.as_bytes());
        let request = |work_limit| assess_fairness_contrast_with_options(
            &document, "Progress", "Base", "Weak",
            &ContrastOptions { baseline_trace: Some(&bytes), work_limit, ..Default::default() },
        ).unwrap();
        let report = request(None);
        assert_eq!(report.status, ContrastStatus::Complete);
        assert_eq!(report.baseline.origin, ContrastOrigin::Supplied);
        assert!(report.baseline.check.is_none());
        assert_eq!(report.stages[0].stage, ContrastStage::BaselineReplay);
        assert_eq!(report.baseline.trace.as_ref().unwrap().bytes(), bytes);
        assert_eq!(blockers(&report), ["deliver"]);
        assert_eq!(outcome(&report.alternative), Outcome::Holds);
        assert_eq!(request(Some(report.work)).status, ContrastStatus::Complete);

        let zero = request(Some(0));
        assert_eq!(zero.status, ContrastStatus::Cutoff(None));
        assert_eq!(zero.baseline.origin, ContrastOrigin::Supplied);
        assert!(zero.baseline.trace.is_none());
        assert!(zero.alternative.check.is_none());
    }
}

#[test]
fn supplied_lasso_rejects_valid_foreign_selection_at_zero_budget() {
    use model_workbench::{
        ContrastOptions, Value, assess_fairness_contrast_with_options, check_instance,
    };

    let document = prepare(DELIVERY).unwrap();
    let foreign_source = prepare(&format!("\n{DELIVERY}")).unwrap();
    let wrong_document =
        encode_trace(&check(&foreign_source, "Base", "Progress", None).unwrap()).unwrap();
    let wrong_scenario =
        encode_trace(&check(&document, "Different", "Progress", None).unwrap()).unwrap();
    let pin = delivery_pin(Value::Bool(true));
    let wrong_pin = delivery_pin(Value::Bool(false));
    let wrong_instance =
        encode_trace(&check_instance(&document, "Free", "Progress", &wrong_pin, None).unwrap())
            .unwrap();
    for (source, baseline, instance, bytes) in [
        (&foreign_source, "Base", None, wrong_document),
        (&document, "Base", None, wrong_scenario),
        (&document, "Free", Some(&pin), wrong_instance),
    ] {
        assert!(replay(source, &bytes, None).is_ok());
        let error = assess_fairness_contrast_with_options(
            &document,
            "Progress",
            baseline,
            "Weak",
            &ContrastOptions {
                baseline_trace: Some(&bytes),
                instance,
                work_limit: Some(0),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    }
}
