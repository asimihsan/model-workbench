//! Negative controls for the observation boundary, with raw and changed evidence.
use std::error::Error;

use model_workbench::{SessionModel, prepare};
use serde::Serialize;

use super::matcher::{Assessment, Field, Projection, Recording, execute, recheck};
use super::receiver::{Command, Reply, Request, Variant};
use super::{COMMANDS, LIMIT, PROPERTY, SOURCE};

#[derive(Serialize)]
pub(crate) struct MappingControl {
    defect: &'static str,
    weakened_mapping: &'static str,
    full: Assessment,
    weakened: Assessment,
    donor_step: Option<usize>,
    replaced_step: Option<usize>,
    receiver_recording_before_injection: Option<Recording>,
    baseline: Recording,
    mapped: Recording,
}

const SHORT: [Command; 2] = [
    Command::Submit(Request::First),
    Command::Deliver(Request::First),
];
const RETRY: [Command; 3] = [SHORT[0], SHORT[1], Command::Deliver(Request::First)];
const TWO_RETRIES: [Command; 4] = [
    RETRY[0],
    RETRY[1],
    RETRY[2],
    Command::Deliver(Request::First),
];

pub(crate) fn run() -> Result<Vec<MappingControl>, Box<dyn Error>> {
    let document = prepare(SOURCE)?;
    let model = SessionModel::prepare(&document, "Safe", PROPERTY)?;
    let instance = model.bind(None, LIMIT)?;
    let full_projection = Projection::DurableMarkers;
    let mut results = Vec::new();

    let crash_and_retry: Vec<Command> = serde_json::from_str(COMMANDS)?;
    for (defect, mapping, variant, commands, projection, expected) in [
        (
            "duplicate effect with a correct duplicate reply",
            "omit first request's application count",
            Variant::DuplicateEffect,
            &RETRY[..],
            Projection::WithoutFirstApplicationCount,
            (Some((3, Field::Applications)), None),
        ),
        (
            "marker is volatile",
            "omit durable markers on a same-process retry",
            Variant::Volatile,
            &RETRY[..],
            Projection::EffectsAndReplies,
            (Some((2, Field::Markers)), None),
        ),
        (
            "marker is volatile",
            "omit durable markers before a crash and retry",
            Variant::Volatile,
            &crash_and_retry[..],
            Projection::EffectsAndReplies,
            (Some((2, Field::Markers)), Some((5, Field::Applications))),
        ),
        (
            "effect written under the other request",
            "swap the two effect identities",
            Variant::WrongEffectIdentity,
            &SHORT[..],
            Projection::SwappedApplicationIdentities,
            (Some((2, Field::Applications)), None),
        ),
        (
            "correct effect identity",
            "swap the two effect identities",
            Variant::Atomic,
            &SHORT[..],
            Projection::SwappedApplicationIdentities,
            (None, Some((2, Field::Applications))),
        ),
    ] {
        let (baseline, full) = execute(&instance, full_projection, variant, commands, LIMIT)?;
        let (mapped, weakened) = execute(&instance, projection, variant, commands, LIMIT)?;
        if baseline.initial != mapped.initial || baseline.steps != mapped.steps {
            return Err("changing an observation projection changed the execution".into());
        }
        check_pair(&full, &weakened, expected)?;
        results.push(MappingControl {
            defect,
            weakened_mapping: mapping,
            full,
            weakened,
            baseline,
            mapped,
            donor_step: None,
            replaced_step: None,
            receiver_recording_before_injection: None,
        });
    }

    for (commands, next) in [
        (&RETRY[..], None),
        (&TWO_RETRIES[..], Some((4, Field::Applications))),
    ] {
        let (baseline, full) = execute(
            &instance,
            full_projection,
            Variant::DuplicateEffect,
            commands,
            LIMIT,
        )?;
        let mut mapped = baseline.clone();
        mapped.steps[2].observed = baseline.steps[1].observed;
        let weakened = recheck(&instance, full_projection, &mapped, commands, LIMIT)?;
        check_pair(&full, &weakened, (Some((3, Field::Applications)), next))?;
        results.push(MappingControl {
            defect: "duplicate effect with a correct duplicate reply",
            weakened_mapping: "reuse the previous storage snapshot",
            full,
            weakened,
            baseline,
            mapped,
            donor_step: Some(2),
            replaced_step: Some(3),
            receiver_recording_before_injection: None,
        });
    }

    // Inject a reply fault in the captured output while keeping durable state intact.
    let (original, clean) = execute(
        &instance,
        full_projection,
        Variant::Atomic,
        &TWO_RETRIES,
        LIMIT,
    )?;
    if clean != Assessment::Matched {
        return Err("healthy control unexpectedly disagrees".into());
    }
    let mut baseline = original.clone();
    baseline.steps[3].reply = Reply::Applied(Request::First);
    let full = recheck(&instance, full_projection, &baseline, &TWO_RETRIES, LIMIT)?;
    let mut mapped = baseline.clone();
    mapped.steps[3].reply = baseline.steps[2].reply;
    let weakened = recheck(&instance, full_projection, &mapped, &TWO_RETRIES, LIMIT)?;
    check_pair(&full, &weakened, (Some((4, Field::Reply)), None))?;
    results.push(MappingControl {
        defect: "injected applied reply after a duplicate",
        weakened_mapping: "reuse the previous reply",
        full,
        weakened,
        baseline,
        mapped,
        donor_step: Some(3),
        replaced_step: Some(4),
        receiver_recording_before_injection: Some(original),
    });
    Ok(results)
}

type Expected = Option<(usize, Field)>;

fn check_pair(
    full: &Assessment,
    weakened: &Assessment,
    expected: (Expected, Expected),
) -> Result<(), Box<dyn Error>> {
    let agrees = |actual: &Assessment, expected: Expected| match (actual, expected) {
        (Assessment::Matched, None) => true,
        (Assessment::Mismatch { step, field, .. }, Some((index, differing))) => {
            (*step, *field) == (index, differing)
        }
        _ => false,
    };
    if !agrees(full, expected.0) || !agrees(weakened, expected.1) {
        return Err(format!("observation control disagreed: {full:?}, {weakened:?}").into());
    }
    Ok(())
}

#[test]
fn observation_mapping_controls_distinguish_misses_delays_and_false_alarms() {
    let controls = run().unwrap();
    assert_eq!(controls.len(), 8);
    let swap = controls
        .iter()
        .find(|control| control.defect == "correct effect identity")
        .unwrap();
    assert!(matches!(
        swap.weakened,
        Assessment::Mismatch { expected: Some(expected), observed, compared_applications, .. }
        if expected.applications == [1, 0] && observed.applications == [1, 0]
            && compared_applications == [Some(0), Some(1)]
    ));
}

#[test]
fn dropping_the_first_count_still_checks_the_second_request() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Safe", PROPERTY).unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let commands = [
        Command::Submit(Request::Second),
        Command::Deliver(Request::Second),
        Command::Deliver(Request::Second),
    ];
    let (_, assessment) = execute(
        &instance,
        Projection::WithoutFirstApplicationCount,
        Variant::DuplicateEffect,
        &commands,
        LIMIT,
    )
    .unwrap();
    assert!(matches!(
        assessment,
        Assessment::Mismatch {
            step: 3,
            field: Field::Applications,
            ..
        }
    ));
}
