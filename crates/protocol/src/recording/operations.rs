//! A normalized command can span an explicitly bounded modeled operation.
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use super::decode::{decode, decode_document, mapping_shape, objects, read_document, report_shape};
use super::{
    ArgumentMapping, ComparedObservation, DecodeError, OBSERVATION_MAPPING_BYTE_LIMIT,
    ObservationCandidate, ObservationMapping, RECORDING_CHECK_BYTE_LIMIT, RECORDING_STEP_LIMIT,
    RecordingCompletion, RecordingStop,
};
use crate::configuration::valid_digest;
use crate::strict_json::binding_shapes;
use crate::{Binding, Instance, STUTTER_ACTION, Witness, WorkUnits};
use std::collections::BTreeSet;

pub const INTERNAL_STEP_LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum OperationMappingSchema {
    #[serde(rename = "model-workbench/operation-mapping/v1")]
    V1,
}

/// Reuse ordinary entry, argument and reply rules. Selected commands also
/// have explicit internal actions and a modeled completion condition.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OperationMapping {
    pub schema: OperationMappingSchema,
    pub observations: ObservationMapping,
    pub operations: Vec<Operation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub command: String,
    pub internal: Vec<InternalAction>,
    pub internal_steps: usize,
    /// All bindings must match the modeled destination before checking the reply.
    pub complete_when: Vec<Binding>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct InternalAction {
    pub action: String,
    pub arguments: Vec<ArgumentMapping>,
}

impl OperationMapping {
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mapping: Self = decode(bytes, OBSERVATION_MAPPING_BYTE_LIMIT, |doc| {
            doc["schema"].is_string()
                && doc["observations"]["schema"].is_string()
                && mapping_shape(&doc["observations"])
                && objects(&doc["operations"], |operation| {
                    binding_shapes(&operation["complete_when"])
                        && objects(&operation["internal"], |action| {
                            objects(&action["arguments"], |_| true)
                        })
                })
        })?;
        if mapping.operations.is_empty()
            || mapping.operations.len() > 64
            || !unique(
                mapping
                    .operations
                    .iter()
                    .map(|operation| operation.command.as_str()),
            )
            || mapping.operations.iter().any(|operation| {
                operation.internal_steps > INTERNAL_STEP_LIMIT
                    || operation.internal.len() > 64
                    || operation.complete_when.is_empty()
                    || operation.complete_when.len() > 64
                    || !unique(
                        operation
                            .complete_when
                            .iter()
                            .map(|binding| binding.name.as_str()),
                    )
                    || !mapping
                        .observations
                        .commands
                        .iter()
                        .any(|entry| entry.command == operation.command)
            })
        {
            return Err(DecodeError::Inventory);
        }
        if mapping
            .operations
            .iter()
            .flat_map(|operation| &operation.internal)
            .any(|action| action.action == STUTTER_ACTION)
        {
            return Err(DecodeError::Data(serde::de::Error::custom(
                "an internal action must be named",
            )));
        }
        Ok(mapping)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum OperationRecordingSchema {
    #[serde(rename = "model-workbench/operation-recording-check/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OperationRecordingCheck {
    pub schema: OperationRecordingSchema,
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub implementation_revision: String,
    pub mapping_revision: String,
    pub mapping_sha256: String,
    pub recording_sha256: String,
    pub completion: RecordingCompletion,
    pub work_limit: WorkUnits,
    pub work: WorkUnits,
    pub result: OperationRecordingOutcome,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum OperationRecordingOutcome {
    Matched {
        path: Witness,
        /// Cumulative modeled steps after each external command, counting from one.
        command_ends: Vec<usize>,
    },
    Mismatch {
        step: usize,
        observed: ComparedObservation,
        expected_examples: Vec<ObservationCandidate>,
    },
    Unresolved {
        step: usize,
        reason: RecordingStop,
    },
}

impl OperationRecordingCheck {
    /// Validate portable boundaries and counts. The engine must independently
    /// verify that the recorded observations match the modeled execution.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        Self::decode_document(read_document(bytes, RECORDING_CHECK_BYTE_LIMIT)?)
    }

    pub(super) fn decode_document(doc: Json) -> Result<Self, DecodeError> {
        let report: Self = decode_document(doc, |doc| {
            doc["schema"].is_string()
                && doc["completion"].is_string()
                && report_shape(doc)
                && (doc["result"]["status"] != "unresolved" || doc["result"]["reason"].is_string())
        })?;
        if report.work.0 > report.work_limit.0 {
            return Err(DecodeError::WorkCounts);
        }
        if !valid_digest(&report.source_sha256)
            || !valid_digest(&report.mapping_sha256)
            || !valid_digest(&report.recording_sha256)
            || report.implementation_revision.is_empty()
            || report.mapping_revision.is_empty()
        {
            return Err(DecodeError::Inventory);
        }
        let bounded = match &report.result {
            OperationRecordingOutcome::Matched { path, command_ends } => {
                let mut previous = 0;
                report.completion == RecordingCompletion::Complete
                    && command_ends.iter().all(|&end| {
                        let valid = path
                            .steps
                            .get(previous..end)
                            .and_then(|segment| segment.split_first())
                            .is_some_and(|(_, internal)| {
                                internal.len() <= INTERNAL_STEP_LIMIT
                                    && internal.iter().all(|step| step.action != STUTTER_ACTION)
                            });
                        previous = end;
                        valid
                    })
                    && previous == path.steps.len()
            }
            OperationRecordingOutcome::Unresolved {
                step,
                reason: RecordingStop::Interrupted,
            } => {
                report.completion == RecordingCompletion::Interrupted
                    && (1..=RECORDING_STEP_LIMIT + 1).contains(step)
            }
            OperationRecordingOutcome::Mismatch { step, .. }
            | OperationRecordingOutcome::Unresolved { step, .. } => *step <= RECORDING_STEP_LIMIT,
        };
        if !bounded {
            return Err(DecodeError::Inventory);
        }
        Ok(report)
    }
}

fn unique<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = BTreeSet::new();
    names.into_iter().all(|name| seen.insert(name))
}
