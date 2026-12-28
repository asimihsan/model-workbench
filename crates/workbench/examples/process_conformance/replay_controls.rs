// SPDX-License-Identifier: MPL-2.0

use std::{error::Error, fs, fs::File, io::Write, path::Path};

use model_workbench::{
    Binding, ComparedObservation, DEFAULT_WORK_LIMIT, Document, ExternalRecording,
    ObservationCandidate, ObservationMapping, RecordingCompletion, RecordingOutcome, RecordingStop,
    ReplyMapping, Value, check_recording,
};

use super::digest;

const ACK_STEP: usize = 8;

#[derive(Clone, Copy)]
enum Cursor {
    Required,
    Missing,
    Omitted,
}

enum Expected {
    Mismatch(usize),
    Unresolved(usize, RecordingStop),
}

struct Control {
    name: &'static str,
    cursor: Cursor,
    relabel_stale_reply: bool,
    stop_after_ack: bool,
    expected: Expected,
}

const CONTROLS: [Control; 5] = [
    Control {
        name: "required-cursor-missing",
        cursor: Cursor::Missing,
        relabel_stale_reply: false,
        stop_after_ack: false,
        expected: Expected::Unresolved(ACK_STEP, RecordingStop::MissingObservation),
    },
    Control {
        name: "reply-without-cursor",
        cursor: Cursor::Omitted,
        relabel_stale_reply: false,
        stop_after_ack: false,
        expected: Expected::Mismatch(ACK_STEP),
    },
    Control {
        name: "cursor-without-reply-discrimination",
        cursor: Cursor::Required,
        relabel_stale_reply: true,
        stop_after_ack: false,
        expected: Expected::Mismatch(ACK_STEP),
    },
    Control {
        name: "both-weakened",
        cursor: Cursor::Omitted,
        relabel_stale_reply: true,
        stop_after_ack: false,
        expected: Expected::Mismatch(ACK_STEP + 1),
    },
    Control {
        name: "both-weakened-interrupted",
        cursor: Cursor::Omitted,
        relabel_stale_reply: true,
        stop_after_ack: true,
        expected: Expected::Unresolved(ACK_STEP + 1, RecordingStop::Interrupted),
    },
];

fn mutate(
    original_mapping: &ObservationMapping,
    original: &ExternalRecording,
    control: &Control,
) -> Result<(ObservationMapping, ExternalRecording), Box<dyn Error>> {
    let mut mapping = original_mapping.clone();
    let mut recording = original.clone();
    if matches!(control.cursor, Cursor::Missing | Cursor::Omitted) {
        let Some(observed) = &mut recording.steps[ACK_STEP - 1].destination else {
            return Err("Replay Identity stale acknowledgment has no checkpoint".into());
        };
        let original_count = observed.len();
        observed.retain(|binding| binding.name != "cursor");
        if original_count != observed.len() + 1 {
            return Err("Replay Identity stale acknowledgment must observe its cursor".into());
        }
    }
    if matches!(control.cursor, Cursor::Omitted) {
        let cursor = mapping
            .fields
            .iter_mut()
            .find(|field| field.field == "cursor" && field.required)
            .ok_or("Replay Identity cursor must originally be required")?;
        cursor.required = false;
    }
    if control.relabel_stale_reply {
        let alternative = mapping
            .commands
            .iter_mut()
            .filter(|command| command.command == "confirm")
            .flat_map(|command| &mut command.alternatives)
            .find(|alternative| alternative.action == "receiveOriginalAck")
            .ok_or("Replay Identity lacks its stale acknowledgment mapping")?;
        if !matches!(&alternative.reply, ReplyMapping::Destination { field, .. } if field == "lastAck")
        {
            return Err("Replay Identity must originally distinguish replies by lastAck".into());
        }
        // Simulate a mapper reusing the captured rejection as the expected reply.
        // The raw recorded reply and the model transition are unchanged.
        alternative.reply = ReplyMapping::Literal {
            value: "ack:rejected".into(),
        };
    }
    if control.stop_after_ack {
        recording.steps.truncate(ACK_STEP);
        recording.completion = RecordingCompletion::Interrupted;
    }
    if matches!(control.cursor, Cursor::Omitted) || control.relabel_stale_reply {
        mapping.revision = format!("{}/{}", mapping.revision, control.name);
    }
    recording.mapping_revision.clone_from(&mapping.revision);
    Ok((mapping, recording))
}

fn cursor_is(fields: &[Binding], name: &str) -> bool {
    fields.iter().any(|binding| {
        binding.name == "cursor" && matches!(&binding.value, Value::Atom(atom) if atom.name == name)
    })
}

fn explains_mismatch(
    control: &Control,
    step: usize,
    actual: &ComparedObservation,
    expected: &[ObservationCandidate],
) -> bool {
    if actual.command.as_deref() != Some("confirm") {
        return false;
    }
    if step == ACK_STEP + 1 {
        // The stale acknowledgment passed the weakened mapping, but advanced
        // the model cursor so it can no longer confirm the first replay.
        return expected.is_empty() && actual.reply.as_deref() == Some("ack:accepted");
    }
    let [expected] = expected else {
        return false;
    };
    let expected_reply = if control.relabel_stale_reply {
        "ack:rejected"
    } else {
        "ack:accepted"
    };
    let cursor_matches_control = if matches!(control.cursor, Cursor::Omitted) {
        actual.fields.iter().all(|binding| binding.name != "cursor")
    } else {
        cursor_is(&actual.fields, "Empty")
    };
    step == ACK_STEP
        && actual.reply.as_deref() == Some("ack:rejected")
        && expected.action.as_deref() == Some("receiveOriginalAck")
        && expected.reply.as_deref() == Some(expected_reply)
        && cursor_is(&expected.fields, "Second")
        && cursor_matches_control
        && actual
            .fields
            .iter()
            .filter(|binding| binding.name != "cursor")
            .all(|binding| expected.fields.contains(binding))
}

pub(super) fn verify(
    document: &Document,
    original_mapping: &[u8],
    original_recording: &[u8],
    exports: &Path,
) -> Result<(), Box<dyn Error>> {
    let mapping: ObservationMapping = serde_json::from_slice(original_mapping)?;
    let recording: ExternalRecording = serde_json::from_slice(original_recording)?;
    if recording.steps.len() != 11
        || recording.steps[ACK_STEP - 1].command != "confirm"
        || recording.steps[ACK_STEP - 1].reply.as_deref() != Some("ack:rejected")
    {
        return Err("Replay Identity controls require the original eleven-step capture".into());
    }

    let directory = exports.join("observation-controls");
    fs::create_dir(&directory)?;
    for control in CONTROLS {
        let (mapping, mut recording) = mutate(&mapping, &recording, &control)?;
        let mapping_bytes = serde_json::to_vec_pretty(&mapping)?;
        recording.mapping_sha256 = digest(&mapping_bytes);
        let recording_bytes = serde_json::to_vec_pretty(&recording)?;
        let report = check_recording(
            document,
            &recording.scenario,
            &mapping_bytes,
            &recording_bytes,
            DEFAULT_WORK_LIMIT,
        )?;
        let agrees = match (&control.expected, &report.result) {
            (
                Expected::Mismatch(at),
                RecordingOutcome::Mismatch {
                    step,
                    observed,
                    expected_examples,
                },
            ) => at == step && explains_mismatch(&control, *step, observed, expected_examples),
            (Expected::Unresolved(at, stop), RecordingOutcome::Unresolved { step, reason }) => {
                at == step && stop == reason
            }
            _ => false,
        };
        if !agrees {
            return Err(format!(
                "Replay Identity observation control {} disagrees",
                control.name
            )
            .into());
        }
        let output = directory.join(control.name);
        fs::create_dir(&output)?;
        File::create_new(output.join("mapping.json"))?.write_all(&mapping_bytes)?;
        File::create_new(output.join("recording.json"))?.write_all(&recording_bytes)?;
        serde_json::to_writer_pretty(File::create_new(output.join("check.json"))?, &report)?;
    }
    Ok(())
}
