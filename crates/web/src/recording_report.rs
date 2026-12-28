//! Bind native conformance evidence to the exact source and recorded commands.

use serde::Deserialize;
use serde_json::Value;

use crate::artifact_digest::sha256;

pub(crate) const RECORDING_LIMIT: usize = 256 * 1024;
const MAX_STEPS: usize = 256;
const MAX_EXPECTED_EXAMPLES: usize = 8;

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Identity {
    source_sha256: String,
    scenario: String,
    property: String,
    instance: Value,
    implementation_revision: String,
    mapping_revision: String,
    mapping_sha256: String,
    completion: Completion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Completion {
    Complete,
    Interrupted,
}

#[derive(Debug, Deserialize)]
struct Recording {
    schema: String,
    #[serde(flatten)]
    identity: Identity,
    initial: Option<Vec<Field>>,
    steps: Vec<Command>,
}

#[derive(Debug, Deserialize)]
struct Report {
    schema: String,
    #[serde(flatten)]
    identity: Identity,
    recording_sha256: String,
    work: String,
    work_limit: String,
    result: Outcome,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct Field {
    pub(crate) name: String,
    pub(crate) value: Value,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Command {
    pub(crate) command: String,
    pub(crate) arguments: Vec<Field>,
    pub(crate) reply: Option<String>,
    pub(crate) destination: Option<Vec<Field>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Observed {
    command: Option<String>,
    arguments: Vec<Field>,
    reply: Option<String>,
    fields: Vec<Field>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Expected {
    pub(crate) action: Option<String>,
    pub(crate) reply: Option<String>,
    pub(crate) fields: Vec<Field>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ModelPath {
    #[serde(rename = "initial")]
    _initial: Vec<Field>,
    steps: Vec<ModelStep>,
}

#[derive(Debug, Deserialize)]
struct ModelStep {
    #[serde(rename = "action")]
    _action: String,
    #[serde(rename = "arguments")]
    _arguments: Vec<Field>,
    #[serde(rename = "destination")]
    _destination: Vec<Field>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum Outcome {
    Matched {
        steps: usize,
        path: ModelPath,
    },
    Mismatch {
        step: usize,
        observed: Observed,
        expected_examples: Vec<Expected>,
    },
    Unresolved {
        step: usize,
        reason: Stop,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stop {
    Budget,
    MissingObservation,
    Interrupted,
}

#[derive(Debug)]
pub(crate) struct RecordingInvestigation {
    source: String,
    pub(crate) scenario: String,
    pub(crate) property: String,
    pub(crate) implementation_revision: String,
    pub(crate) mapping_revision: String,
    pub(crate) mapping_sha256: String,
    pub(crate) initial: Option<Vec<Field>>,
    pub(crate) steps: Vec<Command>,
    pub(crate) outcome: Outcome,
}

impl RecordingInvestigation {
    pub(crate) fn read(source: &str, recording: &str, report: &str) -> Result<Self, String> {
        if recording.len() > RECORDING_LIMIT {
            return Err("The normalized recording exceeds its byte limit.".into());
        }
        let normalized: Recording = serde_json::from_str(recording)
            .map_err(|error| format!("Invalid normalized recording: {error}"))?;
        let native: Report = serde_json::from_str(report)
            .map_err(|error| format!("Invalid recording check report: {error}"))?;

        if normalized.schema != "model-workbench/recording/v1"
            || native.schema != "model-workbench/recording-check/v1"
        {
            return Err("Expected a version 1 recording and check report.".into());
        }
        if native.identity.source_sha256 != sha256(source.as_bytes()) {
            return Err("The recording check belongs to a different model source.".into());
        }
        if native.recording_sha256 != sha256(recording.as_bytes())
            || native.identity != normalized.identity
        {
            return Err("The recording check does not match the selected recording.".into());
        }
        if normalized.steps.len() > MAX_STEPS
            || normalized.identity.implementation_revision.is_empty()
            || normalized.identity.scenario.is_empty()
            || normalized.identity.property.is_empty()
            || normalized.identity.mapping_revision.is_empty()
            || !valid_digest(&normalized.identity.mapping_sha256)
        {
            return Err("The normalized recording has an invalid identity or step count.".into());
        }
        if !matches!(
            (decimal(&native.work), decimal(&native.work_limit)),
            (Some(work), Some(limit)) if work <= limit
        ) {
            return Err("The recording check has invalid work counts.".into());
        }
        if !native.result.matches_recording(&normalized) {
            return Err("The check outcome is inconsistent with the recorded steps.".into());
        }

        let Identity {
            scenario,
            property,
            implementation_revision,
            mapping_revision,
            mapping_sha256,
            ..
        } = normalized.identity;
        Ok(Self {
            source: source.into(),
            scenario,
            property,
            implementation_revision,
            mapping_revision,
            mapping_sha256,
            initial: normalized.initial,
            steps: normalized.steps,
            outcome: native.result,
        })
    }

    pub(crate) fn matches_source(&self, source: &str) -> bool {
        self.source == source
    }
}

impl Outcome {
    fn matches_recording(&self, recording: &Recording) -> bool {
        let len = recording.steps.len();
        let prefix_observed = |steps: usize| {
            recording.initial.is_some()
                && recording.steps.get(..steps).is_some_and(|prefix| {
                    prefix
                        .iter()
                        .all(|step| step.reply.is_some() && step.destination.is_some())
                })
        };
        match self {
            Self::Matched { steps, path } => {
                recording.identity.completion == Completion::Complete
                    && *steps == len
                    && path.steps.len() == len
                    && prefix_observed(len)
            }
            Self::Mismatch {
                step,
                observed,
                expected_examples,
            } => {
                expected_examples.len() <= MAX_EXPECTED_EXAMPLES
                    && expected_examples.iter().all(|example| {
                        example.action.is_some() == (*step > 0)
                            && example.reply.is_some() == (*step > 0)
                    })
                    && if let Some(index) = step.checked_sub(1) {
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
            Self::Unresolved {
                step,
                reason: Stop::Interrupted,
            } => {
                recording.identity.completion == Completion::Interrupted
                    && *step == len + 1
                    && prefix_observed(len)
            }
            Self::Unresolved { step, .. } => {
                *step <= len && step.checked_sub(1).is_none_or(prefix_observed)
            }
        }
    }
}

fn valid_digest(hex: &str) -> bool {
    hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn decimal(text: &str) -> Option<u64> {
    text.parse::<u64>()
        .ok()
        .filter(|value| value.to_string() == text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        assert_eq!(view.scenario, "S");
        assert_eq!(view.property, "Safe");
        assert_eq!(view.implementation_revision, "example-v1");
        assert_eq!(view.mapping_revision, "inbox-v1");
        assert_eq!(view.mapping_sha256, "a".repeat(64));
        assert_eq!(view.initial, Some(vec![]));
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
        assert_eq!(view.steps.len(), 1);

        report["result"]["reason"] = json!("budget");
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
        report["result"]["step"] = json!(1);
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_ok());
        report["work"] = json!("11");
        assert!(RecordingInvestigation::read(source, &recording, &report.to_string()).is_err());
    }
}
