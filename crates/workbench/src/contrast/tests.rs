use super::*;

#[test]
fn an_independent_hold_cannot_override_a_surviving_validated_failure() {
    let survives = ContrastAssessment::Lasso(core::LassoAssessment {
        loop_positions: 1,
        ..Default::default()
    });
    assert_eq!(
        check_consistency(Some(&survives), Outcome::Holds)
            .unwrap_err()
            .kind,
        DiagnosticKind::Evaluation
    );
    assert!(check_consistency(Some(&survives), Outcome::Violation).is_ok());
    assert!(check_consistency(Some(&survives), Outcome::Cutoff).is_ok());
}

#[path = "../../examples/fairness_fixture/print_shop.rs"]
mod print_shop;

#[test]
fn the_same_verified_warmup_loop_is_excluded_by_both_alternatives() {
    use crate::{Atom, Binding, Lasso, STUTTER_ACTION, Step, Value, Witness, check, prepare};

    let (source, _) = print_shop::generate(false);
    let document = prepare(&source).unwrap();
    let property = print_shop::PRINT_PROPERTY;
    let mut baseline = check(&document, "SensitivityGround0", property, None).unwrap();
    let initial = baseline.witness.take().unwrap().initial;
    let mut ordered = initial.clone();
    let atom = |sort: &str, name: &str| {
        Value::Atom(Atom {
            sort: sort.into(),
            name: name.into(),
        })
    };
    let poster = atom("Job", "Poster");
    ordered
        .iter_mut()
        .find(|entry| entry.name == "lastPage")
        .unwrap()
        .value = atom("Page", "One");
    ordered
        .iter_mut()
        .find(|entry| entry.name == "bells")
        .unwrap()
        .value = Value::Set(vec![poster.clone()]);
    baseline.witness = Some(Witness {
        initial,
        steps: vec![
            Step {
                action: "orderPoster".into(),
                arguments: vec![],
                destination: ordered.clone(),
            },
            Step {
                action: STUTTER_ACTION.into(),
                arguments: vec![],
                destination: ordered,
            },
        ],
    });
    baseline.lasso = Some(Lasso {
        grounding: vec![Binding {
            name: "j".into(),
            value: poster,
        }],
        trigger: 1,
        loop_start: 1,
    });
    let bytes = encode_trace(&baseline).unwrap();
    for (scenario, expected) in [
        ("SensitivityGround1", Outcome::Violation),
        ("SensitivityGround9", Outcome::Holds),
    ] {
        let report = assess_fairness_contrast_with_options(
            &document,
            property,
            "SensitivityGround0",
            scenario,
            &ContrastOptions {
                baseline_trace: Some(&bytes),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report.status, ContrastStatus::Complete);
        assert!(report.baseline.check.is_none());
        let verified = report.baseline.trace.unwrap();
        assert_eq!(verified.bytes(), bytes);
        let Some(ContrastAssessment::Lasso(assessment)) = report.assessment else {
            panic!("expected a lasso assessment");
        };
        let evidence = report.rule_evidence.unwrap();
        let mut blocked = evidence
            .iter()
            .filter(|entry| assessment.rules[entry.first_raw].rejects);
        let entry = blocked.next().unwrap();
        assert!(blocked.next().is_none());
        let row = &assessment.rules[entry.first_raw];
        let assumptions = report.alternative.assumptions.unwrap();
        assert_eq!(
            assumptions.obligations[entry.obligation].action,
            "finishWarmup"
        );
        assert_eq!((row.enabled_count, row.satisfied_count), (1, 0));
        let check = report.alternative.check.unwrap().result.unwrap();
        assert_eq!(check.outcome, expected);
        if expected == Outcome::Violation {
            let other = report.alternative.trace.unwrap();
            assert_ne!(other.replay().witness, verified.replay().witness);
        }
    }
}

#[test]
fn the_six_position_lock_loop_reports_exact_acquisition_evidence() {
    use crate::{Atom, Binding, Lasso, Step, Value, Witness, check, prepare};

    let document = prepare(include_str!(
        "../../../../examples/fair-lock/fair_lock.model"
    ))
    .unwrap();
    let mut baseline = check(&document, "Weak", "NoStarvation", None).unwrap();
    let initial = baseline.witness.take().unwrap().initial;
    let mut state = initial.clone();
    let atom = |sort: &str, name: &str| {
        Value::Atom(Atom {
            sort: sort.into(),
            name: name.into(),
        })
    };
    let mut steps = Vec::new();
    for (action, client, phase) in [
        ("request", "alice", "Waiting"),
        ("request", "bob", "Waiting"),
        ("acquire", "bob", "Critical"),
        ("release", "bob", "Idle"),
        ("request", "bob", "Waiting"),
        ("acquire", "bob", "Critical"),
        ("release", "bob", "Idle"),
    ] {
        let client = atom("Client", client);
        let Value::Map(phases) = &mut state[0].value else {
            panic!("expected the phase map");
        };
        phases.iter_mut().find(|(key, _)| key == &client).unwrap().1 = atom("Phase", phase);
        steps.push(Step {
            action: action.into(),
            arguments: vec![Binding {
                name: "c".into(),
                value: client,
            }],
            destination: state.clone(),
        });
    }
    baseline.witness = Some(Witness { initial, steps });
    baseline.lasso = Some(Lasso {
        grounding: vec![Binding {
            name: "c".into(),
            value: atom("Client", "alice"),
        }],
        trigger: 1,
        loop_start: 1,
    });
    let bytes = encode_trace(&baseline).unwrap();
    let replay = crate::replay(&document, &bytes, None).unwrap();
    let verified = verify_identity(&baseline, bytes, replay).unwrap();
    let selection = Elaboration::read(document.tree.root())
        .unwrap()
        .select("Strong", "NoStarvation", Default::default())
        .unwrap();
    let meter = core::Meter::new(Some(DEFAULT_WORK_LIMIT));
    let assessment = assess_replayed_lasso(&selection, verified.replay(), &meter).unwrap();
    let blockers: Vec<_> = assessment.rules.iter().filter(|row| row.rejects).collect();
    assert_eq!(blockers.len(), 1);
    let rule = blockers[0];
    assert_eq!(selection.actions[rule.action].name, "acquire");
    assert_eq!(rule.arguments, [core::Value::Atom("Client".into(), 0)]);
    assert_eq!(
        (
            rule.enabled_count,
            assessment.loop_positions,
            rule.satisfied_count
        ),
        (4, 6, 0)
    );
    let positions: Vec<_> = rule
        .positions
        .iter()
        .enumerate()
        .filter(|(_, position)| position.enabled)
        .map(|(i, _)| i + assessment.loop_start)
        .collect();
    assert_eq!(positions, [1, 2, 4, 5]);
}

#[test]
fn selecting_a_step_preserves_observations_over_the_aligned_prefix() {
    let source = include_str!("../../tests/fixtures/behavior-contrast-prefix.model");
    let document = crate::prepare(source).unwrap();
    for index in [1, 2, 3] {
        let report = assess_behavior_contrast_at(
            &document,
            "Safe",
            "A",
            "B",
            &ContrastOptions {
                observables: &["bad".into()],
                ..Default::default()
            },
            Some(index),
        )
        .unwrap();
        let Some(ContrastAssessment::Behavior(path)) = &report.assessment else {
            panic!("expected a behavior assessment");
        };
        let observed = path.observations.as_ref().unwrap();
        assert_eq!(
            (observed.compared_states, observed.scheduled_states),
            (3, 4)
        );
        assert_eq!(observed.variables[0].differing_states, 1);
        assert_eq!(observed.variables[0].first_different_state, Some(1));
        assert_eq!(path.first_difference.as_ref().unwrap().state, 1);
        match (index, &path.selected_state) {
            (1, Some(step)) => {
                assert_eq!(step.index, 1);
                assert_eq!(step.difference.as_ref().unwrap().state, 1);
            }
            (2, Some(step)) => {
                assert_eq!(step.index, 2);
                assert!(step.difference.is_none());
            }
            (3, None) => {}
            _ => panic!("unexpected selected state at {index}"),
        }
    }
}
