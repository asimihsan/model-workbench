//! Bind native conformance evidence to the exact source and recorded commands.

mod configuration;

use std::collections::{BTreeMap, BTreeSet};

pub(crate) use model_workbench_protocol::Binding as Field;
use model_workbench_protocol::Step;
pub(crate) use model_workbench_protocol::recording::RecordingStop as Stop;
pub(crate) use model_workbench_protocol::recording::operations::OperationRecordingOutcome as Outcome;
use model_workbench_protocol::recording::operations::{
    OperationRecordingCheck, OperationRecordingSchema,
};
use model_workbench_protocol::recording::{
    ExternalRecording, RECORDING_BYTE_LIMIT, RecordingCheck, RecordingCompletion, RecordingOutcome,
    decode_recording, decode_recording_check,
};

use crate::artifact_digest::sha256;

#[derive(Debug)]
pub(crate) struct RecordingInvestigation {
    source: String,
    pub(crate) recording: ExternalRecording,
    pub(crate) recording_sha256: String,
    pub(crate) outcome: Outcome,
    pub(crate) uses_operation_mapping: bool,
}

impl RecordingInvestigation {
    pub(crate) fn read(source: &str, recording: &str, report: &str) -> Result<Self, String> {
        let normalized = decode_recording(recording.as_bytes())
            .map_err(|error| format!("Invalid normalized recording: {error}"))?;
        let (native, uses_operation_mapping) = match decode_recording_check(report.as_bytes()) {
            Ok(legacy) => (into_operation_view(legacy), false),
            Err(legacy_error) => (
                OperationRecordingCheck::decode(report.as_bytes()).map_err(|operation_error| {
                    format!("Invalid recording check report: {legacy_error}; {operation_error}")
                })?,
                true,
            ),
        };

        if native.source_sha256 != sha256(source.as_bytes()) {
            return Err("The recording check belongs to a different model source.".into());
        }
        if native.recording_sha256 != sha256(recording.as_bytes())
            || !same_identity(&native, &normalized)
        {
            return Err("The recording check does not match the selected recording.".into());
        }
        if normalized.scenario.is_empty()
            || normalized.property.is_empty()
            || normalized.mapping_revision.is_empty()
            || !valid_digest(&normalized.mapping_sha256)
        {
            return Err("The normalized recording has an invalid identity.".into());
        }
        if !matches_recording(&native.result, &normalized) {
            return Err("The check outcome is inconsistent with the recorded steps.".into());
        }

        Ok(Self {
            source: source.into(),
            recording: normalized,
            recording_sha256: native.recording_sha256,
            outcome: native.result,
            uses_operation_mapping,
        })
    }

    pub(crate) fn modeled_steps(&self, command: usize) -> &[Step] {
        let Outcome::Matched { path, command_ends } = &self.outcome else {
            return &[];
        };
        let Some(index) = command.checked_sub(1) else {
            return &[];
        };
        let Some(&end) = command_ends.get(index) else {
            return &[];
        };
        let start = index
            .checked_sub(1)
            .map_or(0, |previous| command_ends[previous]);
        &path.steps[start..end]
    }

    /// Produce a complete recording of just the selected observations
    /// so the caller can check that prefix separately.
    pub(crate) fn mismatch_prefix(&self, before: bool) -> Result<(String, String), String> {
        let Outcome::Mismatch { step, .. } = self.outcome else {
            return Err("A recording mismatch is required.".into());
        };
        let steps = if before {
            step.checked_sub(1)
                .ok_or("There is no observation before the initial mismatch.")?
        } else {
            step
        };
        self.observed_prefix(steps)
    }

    pub(crate) fn observed_prefix(&self, steps: usize) -> Result<(String, String), String> {
        if !prefix_observed(&self.recording, steps) {
            return Err("The selected prefix contains missing observations.".into());
        }
        let mut prefix = self.recording.clone();
        prefix.steps.truncate(steps);
        prefix.completion = RecordingCompletion::Complete;
        let bytes = serde_json::to_string(&prefix).map_err(|error| error.to_string())?;
        if bytes.len() > RECORDING_BYTE_LIMIT {
            return Err("The recording prefix exceeds the recording byte limit.".into());
        }
        let name = format!(
            "recording-{}-through-{steps}.json",
            &self.recording_sha256[..12]
        );
        Ok((name, bytes))
    }

    pub(crate) fn matches_source(&self, source: &str) -> bool {
        self.source == source
    }
}

// Normalize for display after the legacy decoder has checked its path length.
fn into_operation_view(report: RecordingCheck) -> OperationRecordingCheck {
    let result = match report.result {
        RecordingOutcome::Matched { steps, path } => Outcome::Matched {
            path,
            command_ends: (1..=steps).collect(),
        },
        RecordingOutcome::Mismatch {
            step,
            observed,
            expected_examples,
        } => Outcome::Mismatch {
            step,
            observed,
            expected_examples,
        },
        RecordingOutcome::Unresolved { step, reason } => Outcome::Unresolved { step, reason },
    };
    OperationRecordingCheck {
        schema: OperationRecordingSchema::V1,
        source_sha256: report.source_sha256,
        scenario: report.scenario,
        property: report.property,
        instance: report.instance,
        implementation_revision: report.implementation_revision,
        mapping_revision: report.mapping_revision,
        mapping_sha256: report.mapping_sha256,
        recording_sha256: report.recording_sha256,
        completion: report.completion,
        work_limit: report.work_limit,
        work: report.work,
        result,
    }
}

fn same_identity(report: &OperationRecordingCheck, recording: &ExternalRecording) -> bool {
    report.source_sha256 == recording.source_sha256
        && report.scenario == recording.scenario
        && report.property == recording.property
        && report.instance == recording.instance
        && report.implementation_revision == recording.implementation_revision
        && report.mapping_revision == recording.mapping_revision
        && report.mapping_sha256 == recording.mapping_sha256
        && report.completion == recording.completion
}

fn prefix_observed(recording: &ExternalRecording, steps: usize) -> bool {
    recording.initial.is_some()
        && recording.steps.get(..steps).is_some_and(|prefix| {
            prefix
                .iter()
                .all(|step| step.reply.is_some() && step.destination.is_some())
        })
}

fn matches_recording(outcome: &Outcome, recording: &ExternalRecording) -> bool {
    let len = recording.steps.len();
    let prefix_observed = |steps| prefix_observed(recording, steps);
    match outcome {
        Outcome::Matched { command_ends, path } => {
            recording.completion == RecordingCompletion::Complete
                && command_ends.len() == len
                && prefix_observed(len)
                && recording
                    .initial
                    .as_ref()
                    .is_some_and(|initial| fields_agree(initial, &path.initial))
                && recording
                    .steps
                    .iter()
                    .zip(command_ends)
                    .all(|(observed, end)| {
                        end.checked_sub(1)
                            .and_then(|index| path.steps.get(index))
                            .is_some_and(|modeled| {
                                observed.destination.as_ref().is_some_and(|fields| {
                                    fields_agree(fields, &modeled.destination)
                                })
                            })
                    })
        }
        Outcome::Mismatch {
            step,
            observed,
            expected_examples,
        } => {
            expected_examples.iter().all(|example| {
                example.action.is_some() == (*step > 0) && example.reply.is_some() == (*step > 0)
            }) && if let Some(index) = step.checked_sub(1) {
                prefix_observed(index)
                    && recording.steps.get(index).is_some_and(|entry| {
                        observed.command.as_ref() == Some(&entry.command)
                            && observed.arguments == entry.arguments
                            && observed.reply.is_some()
                            && observed.reply == entry.reply
                            && Some(&observed.fields) == entry.destination.as_ref()
                    })
            } else {
                observed.command.is_none()
                    && observed.arguments.is_empty()
                    && observed.reply.is_none()
                    && Some(&observed.fields) == recording.initial.as_ref()
            }
        }
        Outcome::Unresolved {
            step,
            reason: Stop::Interrupted,
        } => {
            recording.completion == RecordingCompletion::Interrupted
                && *step == len + 1
                && prefix_observed(len)
        }
        Outcome::Unresolved { step, .. } => {
            *step <= len && step.checked_sub(1).is_none_or(prefix_observed)
        }
    }
}

fn fields_agree(observed: &[Field], modeled: &[Field]) -> bool {
    let by_name: BTreeMap<_, _> = modeled
        .iter()
        .map(|binding| (binding.name.as_str(), &binding.value))
        .collect();
    let mut names = BTreeSet::new();
    by_name.len() == modeled.len()
        && observed.iter().all(|binding| {
            names.insert(binding.name.as_str())
                && by_name.get(binding.name.as_str()) == Some(&&binding.value)
        })
}

fn valid_digest(hex: &str) -> bool {
    hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests;
