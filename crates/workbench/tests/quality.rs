use model_workbench::{
    Binding, DiagnosticKind, GroundedAction, QualityFinding, QualityProbe, STUTTER_ACTION, Value,
    check, encode_trace, inspect_quality, prepare,
};

const MODEL: &str = r"
model Events {
  var done: Bool
  init { not done }
  action noop() when true { done := done }
  action record(flag: Bool) when flag { done := true }
  temporal Progress = always(not done implies eventually(done))
  scenario S {}
  check Progress in S
}
";

fn event(name: &str) -> GroundedAction {
    GroundedAction {
        name: name.into(),
        arguments: vec![],
    }
}

#[test]
fn required_events_use_recorded_labels_and_count_named_noops() {
    let document = prepare(MODEL).unwrap();
    let mut report = check(&document, "S", "Progress", None).unwrap();
    assert_eq!(report.witness.as_ref().unwrap().steps.len(), 1);
    for (label, finding, position) in [
        (STUTTER_ACTION, QualityFinding::WitnessEventsMissing, None),
        ("noop", QualityFinding::WitnessRequirementsMet, Some(1)),
    ] {
        report.witness.as_mut().unwrap().steps[0].action = label.into();
        let bytes = encode_trace(&report).unwrap();
        let observed = inspect_quality(
            &document,
            "S",
            "Progress",
            None,
            QualityProbe::Witness {
                trace: &bytes,
                required: &[event("noop")],
            },
            None,
        )
        .unwrap();
        assert_eq!(observed.finding, finding);
        assert!(observed.diagnostic.is_none());
        let witness = observed.witness.unwrap();
        assert!(witness.complete);
        assert_eq!(witness.events[0].first_call, position);
    }
}

#[test]
fn incorrect_argument_sort_and_failed_replay_do_not_become_missing_events() {
    let document = prepare(MODEL).unwrap();
    let report = check(&document, "S", "Progress", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    let wrong = GroundedAction {
        name: "record".into(),
        arguments: vec![Binding {
            name: "flag".into(),
            value: Value::Nat(0),
        }],
    };
    let observed = inspect_quality(
        &document,
        "S",
        "Progress",
        None,
        QualityProbe::Witness {
            trace: &bytes,
            required: &[wrong],
        },
        None,
    )
    .unwrap();
    assert_eq!(observed.finding, QualityFinding::Unknown);
    assert_eq!(observed.diagnostic.unwrap().kind, DiagnosticKind::Input);
    assert!(observed.witness.is_none());
    assert!(!observed.work_is_lower_bound);

    let invalid = inspect_quality(
        &document,
        "S",
        "Progress",
        None,
        QualityProbe::Witness {
            trace: b"{}",
            required: &[event("noop")],
        },
        None,
    )
    .unwrap();
    assert_eq!(invalid.finding, QualityFinding::Unknown);
    assert_eq!(
        invalid.diagnostic.unwrap().kind,
        DiagnosticKind::InvalidReplay
    );
    assert!(invalid.work_is_lower_bound);
}

#[test]
fn cutoff_before_the_event_scan_finishes_does_not_establish_absence() {
    let document = prepare(MODEL).unwrap();
    let report = check(&document, "S", "Progress", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    let run = |limit| {
        inspect_quality(
            &document,
            "S",
            "Progress",
            None,
            QualityProbe::Witness {
                trace: &bytes,
                required: &[event("noop")],
            },
            limit,
        )
        .unwrap()
    };
    let full = run(None);
    assert!(full.work < 1_000);
    let mut stopped_after_replay = false;
    for budget in 0..full.work {
        let partial = run(Some(budget));
        assert_eq!(partial.finding, QualityFinding::Unknown);
        assert_eq!(partial.diagnostic.unwrap().kind, DiagnosticKind::Cutoff);
        assert!(partial.work <= budget);
        if let Some(witness) = partial.witness {
            assert!(!witness.complete);
            stopped_after_replay = true;
        }
    }
    assert!(stopped_after_replay);
    assert_eq!(run(Some(full.work)).finding, full.finding);
}

#[test]
fn a_missing_initial_state_does_not_establish_trigger_absence() {
    let document = prepare(&MODEL.replace("init { not done }", "init { false }")).unwrap();
    let observed = inspect_quality(
        &document,
        "S",
        "Progress",
        None,
        QualityProbe::Trigger,
        None,
    )
    .unwrap();
    assert_eq!(observed.finding, QualityFinding::Unknown);
    assert_eq!(
        observed.diagnostic.unwrap().kind,
        DiagnosticKind::NoInitialState
    );
}
