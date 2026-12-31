use model_workbench::{
    DiagnosticKind, FairnessRelaxation, Outcome, check, derive_fairness_relaxation, encode_trace,
    inspect_fairness_assumptions, prepare, replay,
};
use proptest::prelude::*;

const MODEL: &str = r"// Outside the model: α
model Delivery {
  sig Client
  var ready: Bool
  var done: Bool
  init { not ready and not done }
  action toggle() when not done { ready := not ready }
  action deliver(c: Client) when ready and not done { done := true }
  invariant Safe = true
  temporal Progress = always(true implies eventually(done))
  scenario Parent {
    scope Client = {alice}
    assume weak_fair(toggle())
    // Preserve strong_fair in this comment: β
    assume Delivery: all c in Client: (strong_fair)(deliver(c))
  }
  scenario Child extends Parent {}
  scenario Sibling {
    scope Client = {alice}
    assume SiblingOnly: weak_fair(deliver(alice))
  }
  check Progress in Child expect holds
  check Progress in Sibling
  check Safe in Child
}
// Outside the model: γ
";

const DIRECTIVE: &str = "assume Delivery: all c in Client: (strong_fair)(deliver(c))";

#[test]
fn inherited_relaxations_match_handwritten_sources_and_bind_replay() {
    let baseline = prepare(MODEL).unwrap();
    assert_eq!(
        check(&baseline, "Child", "Progress", None).unwrap().outcome,
        Outcome::Holds,
    );

    let variants = [
        (
            FairnessRelaxation::Drop,
            DIRECTIVE,
            MODEL.replace(DIRECTIVE, " "),
        ),
        (
            FairnessRelaxation::Weaken,
            "strong_fair",
            MODEL.replace("(strong_fair)", "(weak_fair)"),
        ),
    ];
    for (operation, target, handwritten_source) in variants {
        let derived =
            derive_fairness_relaxation(&baseline, "Child", "Progress", "Delivery", operation)
                .unwrap();
        assert_eq!(derived.declaring_scenario, "Parent");
        assert_eq!(&MODEL[derived.original_span.clone()], target);
        assert_eq!(derived.source, handwritten_source);

        let derived = prepare(&derived.source).unwrap();
        let exact = check(&derived, "Child", "Progress", None).unwrap();
        let handwritten = check(
            &prepare(&handwritten_source).unwrap(),
            "Child",
            "Progress",
            None,
        )
        .unwrap();
        assert_eq!(exact.outcome, Outcome::Violation);
        assert_eq!(exact.expectation, handwritten.expectation);
        let trace = encode_trace(&exact).unwrap();
        assert_eq!(trace, encode_trace(&handwritten).unwrap());
        assert_eq!(
            Some(replay(&derived, &trace, None).unwrap().witness),
            exact.witness,
        );
        assert_eq!(
            replay(&baseline, &trace, None).unwrap_err().kind,
            DiagnosticKind::InvalidReplay,
        );
    }
}

#[test]
fn validates_temporal_selection_and_effective_label() {
    let baseline = prepare(MODEL).unwrap();
    for (scenario, property, label, operation, kind) in [
        (
            "Child",
            "Progress",
            "SiblingOnly",
            FairnessRelaxation::Drop,
            DiagnosticKind::Input,
        ),
        (
            "Sibling",
            "Progress",
            "Delivery",
            FairnessRelaxation::Drop,
            DiagnosticKind::Input,
        ),
        (
            "Sibling",
            "Progress",
            "SiblingOnly",
            FairnessRelaxation::Weaken,
            DiagnosticKind::Input,
        ),
        (
            "Child",
            "Safe",
            "Delivery",
            FairnessRelaxation::Drop,
            DiagnosticKind::Unsupported,
        ),
    ] {
        let error = derive_fairness_relaxation(&baseline, scenario, property, label, operation)
            .unwrap_err();
        assert_eq!(error.kind, kind);
        if operation == FairnessRelaxation::Weaken {
            assert_eq!(&MODEL[error.span.unwrap()], "weak_fair");
        }
    }
    let invalid = MODEL.replace("deliver(c))", "missing(c))");
    let invalid = prepare(&invalid).unwrap();
    assert!(
        derive_fairness_relaxation(
            &invalid,
            "Child",
            "Progress",
            "Delivery",
            FairnessRelaxation::Drop,
        )
        .unwrap_err()
        .message
        .contains("unknown fairness action")
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn changes_only_the_requested_label(
        directives in prop::collection::vec(any::<bool>(), 1..6),
        selected in 0_usize..5,
        clients in 1_usize..5,
    ) {
        let selected = selected % directives.len();
        let directives: Vec<_> = directives
            .iter()
            .enumerate()
            .map(|(index, strong)| {
                let strength = if *strong { "strong_fair" } else { "weak_fair" };
                format!("assume Rule{index}: all c in Client: ({strength})(deliver(c))")
            })
            .collect();
        let atoms = (0..clients).map(|index| format!("client{index}")).collect::<Vec<_>>();
        let source = MODEL.replace(DIRECTIVE, &directives.join("\n    "))
            .replacen("scope Client = {alice}", &format!("scope Client = {{{}}}", atoms.join(", ")), 1);
        let prepared = prepare(&source).unwrap();
        let target = &directives[selected];
        let label = format!("Rule{selected}");
        let dropped = derive_fairness_relaxation(
            &prepared, "Child", "Progress", &label, FairnessRelaxation::Drop,
        ).unwrap();
        prop_assert_eq!(&dropped.source, &source.replacen(target, " ", 1));
        let original = inspect_groups(&source);
        let expected_groups: Vec<_> = original
            .iter()
            .filter(|(name, _)| name.as_deref() != Some(label.as_str()))
            .collect();
        let dropped_groups = inspect_groups(&dropped.source);
        prop_assert_eq!(dropped_groups.iter().collect::<Vec<_>>(), expected_groups);

        let weakened = derive_fairness_relaxation(
            &prepared, "Child", "Progress", &label, FairnessRelaxation::Weaken,
        );
        if target.contains("strong_fair") {
            let expected = source.replacen(target, &target.replace("strong_fair", "weak_fair"), 1);
            let weakened = weakened.unwrap();
            prop_assert_eq!(&weakened.source, &expected);
            let mut expected_groups = original;
            for (name, rules) in &mut expected_groups {
                if name.as_deref() == Some(label.as_str()) {
                    for rule in rules {
                        rule.kind = model_workbench::FairnessKind::Weak;
                    }
                }
            }
            prop_assert_eq!(inspect_groups(&weakened.source), expected_groups);
        } else {
            prop_assert_eq!(weakened.unwrap_err().kind, DiagnosticKind::Input);
        }
    }
}

fn inspect_groups(source: &str) -> Vec<(Option<String>, Vec<model_workbench::FairnessObligation>)> {
    let prepared = prepare(source).unwrap();
    let report = inspect_fairness_assumptions(&prepared, "Child", "Progress", None, None).unwrap();
    report
        .groups
        .iter()
        .map(|group| {
            let rules = group
                .obligation_indices
                .iter()
                .map(|&index| {
                    let rule = &report.obligations[index];
                    model_workbench::FairnessObligation {
                        kind: rule.kind,
                        action: rule.action.clone(),
                        arguments: rule.arguments.clone(),
                    }
                })
                .collect();
            (group.label().map(str::to_owned), rules)
        })
        .collect()
}

// In this machine toggle may keep delivery intermittently enabled forever.
// One remaining strong delivery rule suffices, however many weak copies exist.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(8))]
    #[test]
    fn streamed_rows_are_independent_edits_with_exact_replay(
        strengths in prop::collection::vec(any::<bool>(), 1..4),
    ) {
        use model_workbench::{RelaxationEvent, RelaxationReplay, RelaxationResult, visit_fairness_relaxations};
        let rules: Vec<_> = strengths.iter().enumerate().map(|(i, strong)| {
            let kind = if *strong { "strong" } else { "weak" };
            format!("assume R{i}: {kind}_fair(deliver(alice))")
        }).collect();
        let original = MODEL.replace(DIRECTIVE, &rules.join("\n    "));
        let prepared = prepare(&original).unwrap();
        let strong = strengths.iter().filter(|s| **s).count();
        let weak = strengths.len() - strong;
        let mut expected = vec![(None, original.clone(), strong)];
        for (i, rule) in rules.iter().enumerate() {
            let left = strong - usize::from(strengths[i]);
            if strengths[i] {
                expected.push((Some((format!("R{i}"), FairnessRelaxation::Weaken, left > 0 && weak > 0)),
                    original.replace(rule, &rule.replace("strong", "weak")), left));
            }
            let retained = if strengths[i] { left > 0 } else { weak > 1 };
            expected.push((Some((format!("R{i}"), FairnessRelaxation::Drop, retained)),
                original.replace(rule, " "), left));
        }
        let mut seen = 0;
        let mut work = 0;
        let mut verified = 0;
        let limit = 5_000_000;
        let summary = visit_fairness_relaxations(&prepared, "Child", "Progress", None, limit, limit, |event| {
            let RelaxationEvent::Row {ordinal, change, result, work: charge} = event else { return Ok(()) };
            assert_eq!(ordinal, seen);
            seen += 1;
            work += charge;
            let (edit, model, remaining) = &expected[ordinal];
            assert_eq!(&change.map(|c| (c.label.to_owned(), c.operation, c.unchanged)), edit);
            let RelaxationResult::Checked {outcome, replay: evidence, source, ..} = result else { panic!("expected completed check") };
            assert_eq!(source, model);
            if *remaining > 0 {
                assert_eq!(outcome, Outcome::Holds);
                assert!(evidence.is_none());
            } else {
                assert_eq!(outcome, Outcome::Violation);
                let Some(RelaxationReplay::Verified(trace)) = evidence else { panic!("expected strict replay") };
                let fresh = replay(&prepare(model).unwrap(), &trace.bytes, Some(trace.work)).unwrap();
                assert_eq!(fresh.work, trace.work);
                verified += fresh.work;
            }
            Ok(())
        }).unwrap();
        prop_assert_eq!(seen, expected.len());
        prop_assert!(!summary.comparison_partial && !summary.replay_incomplete);
        prop_assert_eq!((summary.check_work, summary.verified_replay_work), (work, verified));
        prop_assert_eq!(summary.remaining, limit - work - verified);
    }
}

#[test]
fn opposite_pins_change_the_weakened_result_and_a_visitor_can_stop_before_drop() {
    use model_workbench::{
        Binding, Diagnostic, Instance, RelaxationEvent, RelaxationReplay, RelaxationResult, Value,
        visit_fairness_relaxations,
    };
    let source = MODEL
        .replace("var ready", "const required: Bool\n  var ready")
        .replace("true implies", "required implies");
    let document = prepare(&source).unwrap();
    for required in [false, true] {
        let pin = Instance {
            scope: [("Client".into(), vec!["alice".into()])].into(),
            bindings: vec![Binding {
                name: "required".into(),
                value: Value::Bool(required),
            }],
        };
        let mut rows = Vec::new();
        let error = visit_fairness_relaxations(
            &document,
            "Child",
            "Progress",
            Some(&pin),
            100_000,
            100_000,
            |event| {
                let RelaxationEvent::Row {
                    ordinal, result, ..
                } = event
                else {
                    return Ok(());
                };
                rows.push(ordinal);
                let RelaxationResult::Checked {
                    outcome,
                    replay: evidence,
                    source,
                    ..
                } = result
                else {
                    panic!("expected a completed row")
                };
                if ordinal == 1 && required {
                    assert_eq!(outcome, Outcome::Violation);
                    let Some(RelaxationReplay::Verified(trace)) = evidence else {
                        panic!("expected strict replay")
                    };
                    assert_eq!(
                        replay(&prepare(source).unwrap(), &trace.bytes, None)?.instance,
                        pin
                    );
                } else {
                    assert_eq!(outcome, Outcome::Holds);
                    assert!(evidence.is_none());
                }
                if ordinal == 1 {
                    return Err(Diagnostic {
                        kind: DiagnosticKind::Input,
                        message: "stop after weaken".into(),
                        span: None,
                    });
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.message, "stop after weaken");
        assert_eq!(rows, [0, 1]);
    }
}
