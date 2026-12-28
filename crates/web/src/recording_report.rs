//! Bind native conformance evidence to the exact source and recorded commands.

mod configuration;

use std::collections::{BTreeMap, BTreeSet};

pub(crate) use model_workbench_protocol::Binding as Field;
use model_workbench_protocol::recording::{
    ExternalRecording, RECORDING_BYTE_LIMIT, RecordingCheck, RecordingCompletion, decode_recording,
    decode_recording_check,
};
pub(crate) use model_workbench_protocol::recording::{
    RecordingOutcome as Outcome, RecordingStop as Stop,
};

use crate::artifact_digest::sha256;

#[derive(Debug)]
pub(crate) struct RecordingInvestigation {
    source: String,
    pub(crate) recording: ExternalRecording,
    pub(crate) recording_sha256: String,
    pub(crate) outcome: Outcome,
}

impl RecordingInvestigation {
    pub(crate) fn read(source: &str, recording: &str, report: &str) -> Result<Self, String> {
        let normalized = decode_recording(recording.as_bytes())
            .map_err(|error| format!("Invalid normalized recording: {error}"))?;
        let native = decode_recording_check(report.as_bytes())
            .map_err(|error| format!("Invalid recording check report: {error}"))?;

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
        })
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

fn same_identity(report: &RecordingCheck, recording: &ExternalRecording) -> bool {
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
        Outcome::Matched { steps, path } => {
            recording.completion == RecordingCompletion::Complete
                && *steps == len
                && path.steps.len() == len
                && prefix_observed(len)
                && recording
                    .initial
                    .as_ref()
                    .is_some_and(|initial| fields_agree(initial, &path.initial))
                && recording
                    .steps
                    .iter()
                    .zip(&path.steps)
                    .all(|(observed, modeled)| {
                        observed
                            .destination
                            .as_ref()
                            .is_some_and(|fields| fields_agree(fields, &modeled.destination))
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
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn pair(source: &str, completion: &str, outcome: Value) -> (String, Value) {
        let mut identity = json!({
            "source_sha256": sha256(source.as_bytes()),
            "scenario": "S",
            "property": "Safe",
            "instance": {"scope": {}, "bindings": []},
            "implementation_revision": "example-v1",
            "mapping_revision": "inbox-v1",
            "mapping_sha256": "a".repeat(64),
            "completion": completion,
        });
        let mut recording = identity.clone();
        recording["schema"] = json!("model-workbench/recording/v1");
        recording["initial"] = json!([]);
        recording["steps"] = json!([{
            "command": "deliver",
            "arguments": [],
            "reply": "applied",
            "destination": [],
        }]);
        let recording = recording.to_string();
        identity["schema"] = json!("model-workbench/recording-check/v1");
        identity["recording_sha256"] = json!(sha256(recording.as_bytes()));
        identity["work"] = json!("7");
        identity["work_limit"] = json!("10");
        identity["result"] = outcome;
        (recording, identity)
    }

    #[test]
    fn mismatch_binds_exact_source_recording_and_observed_step() {
        let source = "// résumé\r\n";
        let (recording, mut report) = pair(
            source,
            "complete",
            json!({
                "status": "mismatch",
                "step": 1,
                "observed": {"command": "deliver", "arguments": [], "reply": "applied", "fields": []},
                "expected_examples": [{"action": "deliver", "reply": "duplicate", "fields": []}],
            }),
        );
        let view = RecordingInvestigation::read(source, &recording, &report.to_string()).unwrap();
        assert!(view.matches_source(source));
        assert!(!view.matches_source("// résumé\n"));
        assert_eq!(view.recording.scenario, "S");
        assert_eq!(view.recording.property, "Safe");
        assert_eq!(view.recording.implementation_revision, "example-v1");
        assert_eq!(view.recording.mapping_revision, "inbox-v1");
        assert_eq!(view.recording.mapping_sha256, "a".repeat(64));
        assert_eq!(view.recording.initial, Some(vec![]));
        let Outcome::Mismatch {
            step,
            expected_examples,
            ..
        } = view.outcome
        else {
            panic!("expected mismatch");
        };
        assert_eq!(step, 1);
        assert_eq!(expected_examples[0].action.as_deref(), Some("deliver"));
        assert_eq!(expected_examples[0].reply.as_deref(), Some("duplicate"));
        assert_eq!(expected_examples[0].fields, []);

        assert!(
            RecordingInvestigation::read(source, &format!("{recording}\n"), &report.to_string())
                .is_err()
        );
        report["result"]["observed"]["reply"] = json!("duplicate");
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
        report["result"]["observed"]["reply"] = json!("applied");
        report["result"]["step"] = json!(2);
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
    }

    #[test]
    fn mismatch_prefixes_preserve_observations_and_require_a_new_report() {
        let source = "model X {}";
        let (original, mut report) = pair(
            source,
            "interrupted",
            json!({
                "status": "mismatch",
                "step": 1,
                "observed": {"command": "deliver", "arguments": [], "reply": "applied", "fields": []},
                "expected_examples": [],
            }),
        );
        let mut original: Value = serde_json::from_str(&original).unwrap();
        original["steps"].as_array_mut().unwrap().push(json!({
            "command": "recover", "arguments": [], "reply": null, "destination": null,
        }));
        let original = original.to_string();
        report["recording_sha256"] = json!(sha256(original.as_bytes()));
        let report = report.to_string();
        let view = RecordingInvestigation::read(source, &original, &report).unwrap();
        for (before, steps) in [(true, 0), (false, 1)] {
            let (name, bytes) = view.mismatch_prefix(before).unwrap();
            assert!(name.ends_with(&format!("-through-{steps}.json")));
            let mut expected = view.recording.clone();
            expected.steps.truncate(steps);
            expected.completion = RecordingCompletion::Complete;
            assert_eq!(
                serde_json::from_str::<Value>(&bytes).unwrap(),
                serde_json::to_value(expected).unwrap(),
            );
            assert!(RecordingInvestigation::read(source, &bytes, &report).is_err());
        }
        assert!(view.observed_prefix(2).is_err());
        assert!(view.observed_prefix(3).is_err());
        assert_eq!(view.recording.steps.len(), 2);
        assert_eq!(view.recording.completion, RecordingCompletion::Interrupted);
    }

    #[test]
    fn recording_pin_requires_a_current_source_and_declared_check() {
        use crate::state::{AppState, Description, Inputs, Query};
        use model_workbench_protocol::configuration::ConfigurationArtifact;

        let source = "model X {}";
        let (recording, report) = pair(
            source,
            "complete",
            json!({"status":"mismatch","step":1,
                "observed":{"command":"deliver","arguments":[],"reply":"applied","fields":[]},
                "expected_examples":[]}),
        );
        let view = RecordingInvestigation::read(source, &recording, &report.to_string()).unwrap();
        let mut state = AppState {
            inputs: Inputs {
                source: source.into(),
                ..Inputs::default()
            },
            ..AppState::default()
        };
        assert!(view.configuration_for(&state).is_err());
        state.description = Some(Description {
            model: "X".into(),
            queries: vec![Query {
                scenario: "S".into(),
                property: "Safe".into(),
                kind: "invariant".into(),
            }],
        });
        let artifact = view.configuration_for(&state).unwrap();
        let config: ConfigurationArtifact = serde_json::from_str(&artifact.text).unwrap();
        assert_eq!(config.version, 1);
        assert_eq!(config.payload.model, "X");
        assert_eq!(config.payload.source_sha256, sha256(source.as_bytes()));
        assert_eq!(config.payload.origin_scenario, "S");
        assert_eq!(config.payload.instance, view.recording.instance);
        assert_eq!(
            config.sha256,
            sha256(&serde_json::to_vec(&config.payload).unwrap())
        );
        state.description.as_mut().unwrap().queries[0].kind = "reachable".into();
        assert!(view.configuration_for(&state).is_err());
        state.description.as_mut().unwrap().queries[0].kind = "invariant".into();
        state.busy = true;
        assert!(view.configuration_for(&state).is_err());
        state.busy = false;
        state.inputs.source.push('\n');
        assert!(view.configuration_for(&state).is_err());
    }

    #[test]
    fn matched_report_requires_a_complete_recording_and_well_shaped_path() {
        let source = "model X {}";
        let (original, mut report) = pair(
            source,
            "complete",
            json!({
                "status": "matched",
                "steps": 1,
                "path": {"initial": [], "steps": [{"action": "deliver", "arguments": [], "destination": []}]},
            }),
        );
        assert!(RecordingInvestigation::read(source, &original, &report.to_string()).is_ok());
        let mut changed: Value = serde_json::from_str(&original).unwrap();
        changed["steps"][0]["reply"] = Value::Null;
        let missing_reply = changed.to_string();
        report["recording_sha256"] = json!(sha256(missing_reply.as_bytes()));
        assert!(RecordingInvestigation::read(source, &missing_reply, &report.to_string()).is_err());

        let mut changed: Value = serde_json::from_str(&original).unwrap();
        changed["initial"] = Value::Null;
        let missing_initial = changed.to_string();
        report["recording_sha256"] = json!(sha256(missing_initial.as_bytes()));
        assert!(
            RecordingInvestigation::read(source, &missing_initial, &report.to_string()).is_err()
        );

        report["recording_sha256"] = json!(sha256(original.as_bytes()));
        report["result"]["path"]["steps"][0] = Value::Null;
        assert!(RecordingInvestigation::read(source, &original, &report.to_string()).is_err());
    }

    #[test]
    fn a_saved_model_path_must_agree_with_observed_fields() {
        let source = "model X {}";
        let (recording, mut report) = pair(
            source,
            "complete",
            json!({
                "status": "matched",
                "steps": 1,
                "path": {"initial": [], "steps": [
                    {"action": "differentModeledName", "arguments": [], "destination": []}
                ]},
            }),
        );
        let mut recording: Value = serde_json::from_str(&recording).unwrap();
        let ready = json!([{"name": "ready", "value": {"kind": "bool", "value": true}}]);
        recording["steps"][0]["destination"] = ready.clone();
        let recording = recording.to_string();
        report["recording_sha256"] = json!(sha256(recording.as_bytes()));
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
        report["result"]["path"]["steps"][0]["destination"] = ready.clone();
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_ok());
        report["result"]["path"]["steps"][0]["destination"]
            .as_array_mut()
            .unwrap()
            .insert(
                0,
                json!({"name": "ready", "value": {"kind": "bool", "value": false}}),
            );
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
    }

    #[test]
    fn interrupted_capture_has_no_command_at_its_final_position() {
        let source = "model X {}";
        let (recording, mut report) = pair(
            source,
            "interrupted",
            json!({
                "status": "unresolved", "step": 2, "reason": "interrupted",
            }),
        );
        let view = RecordingInvestigation::read(source, &recording, &report.to_string()).unwrap();
        assert!(matches!(
            view.outcome,
            Outcome::Unresolved {
                step: 2,
                reason: Stop::Interrupted
            }
        ));
        assert_eq!(view.recording.steps.len(), 1);

        report["result"]["reason"] = json!("budget");
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
        report["result"]["step"] = json!(1);
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_ok());
        report["work"] = json!("11");
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
    }
}
