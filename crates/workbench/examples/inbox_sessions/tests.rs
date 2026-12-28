use super::*;
use matcher::Checkpoint;
use receiver::Reply;

#[test]
fn saved_caller_sequence_reproduces_the_defect_and_passes_after_repair() {
    let cases = cases().unwrap();
    confirm_controls(&cases).unwrap();
    assert_eq!(
        cases[0]
            .recording
            .steps
            .iter()
            .map(|row| row.command)
            .collect::<Vec<_>>(),
        cases[1]
            .recording
            .steps
            .iter()
            .map(|row| row.command)
            .collect::<Vec<_>>(),
    );
    assert_eq!(
        cases[1]
            .recording
            .steps
            .last()
            .unwrap()
            .observed
            .applications,
        [2, 1]
    );
}

#[test]
fn prefix_recheck_distinguishes_mismatch_truncation_cutoff_and_changed_identity() {
    let commands: Vec<Command> = serde_json::from_str(COMMANDS).unwrap();
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Safe", PROPERTY).unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let projection = Projection::EffectsAndReplies;
    let (mut faulty, expected) =
        execute(&instance, projection, Variant::Volatile, &commands, LIMIT).unwrap();
    assert!(matches!(expected, Assessment::Mismatch { step: 5, .. }));
    faulty.steps.truncate(5);
    assert_eq!(
        recheck(&instance, projection, &faulty, &commands, LIMIT).unwrap(),
        expected
    );
    assert_eq!(
        verify_with_frontier(&instance, projection, &faulty, &commands, LIMIT).unwrap(),
        FrontierStatus::Mismatch { step: 5 }
    );
    faulty.steps.truncate(4);
    assert_eq!(
        recheck(&instance, projection, &faulty, &commands, LIMIT).unwrap(),
        Assessment::Unresolved { step: 5 }
    );
    assert_eq!(
        recheck(&instance, projection, &faulty, &commands, 0).unwrap(),
        Assessment::Unresolved { step: 0 }
    );
    assert!(
        recheck(
            &instance,
            Projection::DurableMarkers,
            &faulty,
            &commands,
            LIMIT
        )
        .is_err()
    );

    // Changing the first request still leaves the initial state and effect counts equal.
    assert_eq!(
        verify_with_frontier(&instance, projection, &faulty, &commands, LIMIT).unwrap(),
        FrontierStatus::Unresolved { step: 5 }
    );
    faulty.steps[0].command = Command::Submit(Request::Second);
    assert!(recheck(&instance, projection, &faulty, &commands, LIMIT).is_err());

    let (mut good, matched) =
        execute(&instance, projection, Variant::Atomic, &commands, LIMIT).unwrap();
    assert_eq!(matched, Assessment::Matched);
    let mut wrong_source = good.clone();
    wrong_source.identity.source_sha256 = "wrong".into();
    assert!(recheck(&instance, projection, &wrong_source, &commands, LIMIT).is_err());
    let mut wrong_pin = good.clone();
    wrong_pin.identity.instance.bindings.clear();
    assert!(recheck(&instance, projection, &wrong_pin, &commands, LIMIT).is_err());
    let mut initial = instance.open(LIMIT).unwrap();
    initial.select_unique_initial().unwrap();
    assert_eq!(
        recheck(&instance, projection, &good, &commands, initial.work()).unwrap(),
        Assessment::Unresolved { step: 1 }
    );
    good.steps[0] = Checkpoint {
        reply: Reply::Submitted(Request::Second),
        ..good.steps[0]
    };
    assert!(matches!(
        recheck(&instance, projection, &good, &commands, LIMIT).unwrap(),
        Assessment::Mismatch {
            step: 1,
            field: Field::Reply,
            ..
        }
    ));
}
