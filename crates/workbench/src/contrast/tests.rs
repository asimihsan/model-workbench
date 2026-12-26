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
    let original = crate::replay(&document, &bytes, None).unwrap();
    let verified = verify_identity(&baseline, bytes, original).unwrap();
    let elaboration = Elaboration::read(document.tree.root()).unwrap();
    for (scenario, expected) in [
        ("SensitivityGround1", Outcome::Violation),
        ("SensitivityGround9", Outcome::Holds),
    ] {
        let selected = elaboration
            .select(scenario, property, Default::default())
            .unwrap();
        let meter = core::Meter::new(Some(DEFAULT_WORK_LIMIT));
        let assessment = assess_replayed_lasso(&selected, verified.replay(), &meter).unwrap();
        let blocked: Vec<_> = assessment.rules.iter().filter(|row| row.rejects).collect();
        assert_eq!(blocked.len(), 1);
        let row = blocked[0];
        assert_eq!(selected.actions[row.action].name, "finishWarmup");
        assert_eq!((row.enabled_count, row.satisfied_count), (1, 0));
        let check = check(&document, scenario, property, None).unwrap();
        assert_eq!(check.outcome, expected);
        if expected == Outcome::Violation {
            let bytes = encode_trace(&check).unwrap();
            let other = crate::replay(&document, &bytes, None).unwrap();
            assert_ne!(other.witness, verified.replay().witness);
        }
    }
}
