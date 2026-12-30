use std::fmt;

use serde::de::DeserializeOwned;
use serde_json::Value as Json;

use super::{
    EXPECTED_OBSERVATION_LIMIT, ExternalRecording, OBSERVATION_MAPPING_BYTE_LIMIT,
    ObservationMapping, RECORDING_BYTE_LIMIT, RECORDING_CHECK_BYTE_LIMIT, RECORDING_STEP_LIMIT,
    RecordingCheck, RecordingCompletion, RecordingOutcome, RecordingStop,
};
use crate::strict_json::{Strict, binding_shapes, value_shapes};

#[derive(Debug)]
pub enum DecodeError {
    ByteLimit,
    Json(serde_json::Error),
    ObjectShape,
    Data(serde_json::Error),
    Inventory,
    WorkCounts,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ByteLimit => f.write_str("document exceeds its byte limit"),
            Self::Json(error) => write!(f, "invalid recording JSON: {error}"),
            Self::ObjectShape => f.write_str("invalid recording object shape"),
            Self::Data(error) => write!(f, "invalid recording data: {error}"),
            Self::Inventory => f.write_str("recording revision or item count is invalid"),
            Self::WorkCounts => f.write_str("the recording check has invalid work counts"),
        }
    }
}

impl std::error::Error for DecodeError {}

pub fn decode_mapping(bytes: &[u8]) -> Result<ObservationMapping, DecodeError> {
    decode(bytes, OBSERVATION_MAPPING_BYTE_LIMIT, mapping_shape)
}

pub fn decode_recording(bytes: &[u8]) -> Result<ExternalRecording, DecodeError> {
    let recording: ExternalRecording = decode(bytes, RECORDING_BYTE_LIMIT, recording_shape)?;
    if recording.steps.len() > RECORDING_STEP_LIMIT || recording.implementation_revision.is_empty()
    {
        return Err(DecodeError::Inventory);
    }
    Ok(recording)
}

/// Decode a saved report. Establishing the reported outcome requires checking
/// the recording against the model and observation mapping.
pub fn decode_recording_check(bytes: &[u8]) -> Result<RecordingCheck, DecodeError> {
    decode_check_document(read_document(bytes, RECORDING_CHECK_BYTE_LIMIT)?)
}

pub(super) fn decode_check_document(doc: Json) -> Result<RecordingCheck, DecodeError> {
    let report: RecordingCheck = decode_document(doc, report_shape)?;
    if report.work.0 > report.work_limit.0 {
        return Err(DecodeError::WorkCounts);
    }
    let bounded = match &report.result {
        RecordingOutcome::Matched { steps, path } => {
            report.completion == RecordingCompletion::Complete && *steps == path.steps.len()
        }
        RecordingOutcome::Unresolved {
            step,
            reason: RecordingStop::Interrupted,
        } => {
            report.completion == RecordingCompletion::Interrupted
                && (1..=RECORDING_STEP_LIMIT + 1).contains(step)
        }
        RecordingOutcome::Mismatch { step, .. } | RecordingOutcome::Unresolved { step, .. } => {
            *step <= RECORDING_STEP_LIMIT
        }
    };
    if !bounded {
        return Err(DecodeError::Inventory);
    }
    Ok(report)
}

pub(super) fn decode<T: DeserializeOwned>(
    bytes: &[u8],
    limit: usize,
    shape: impl FnOnce(&Json) -> bool,
) -> Result<T, DecodeError> {
    decode_document(read_document(bytes, limit)?, shape)
}

pub(super) fn read_document(bytes: &[u8], limit: usize) -> Result<Json, DecodeError> {
    if bytes.len() > limit {
        return Err(DecodeError::ByteLimit);
    }
    let Strict(doc) = serde_json::from_slice(bytes).map_err(DecodeError::Json)?;
    Ok(doc)
}

pub(super) fn decode_document<T: DeserializeOwned>(
    doc: Json,
    shape: impl FnOnce(&Json) -> bool,
) -> Result<T, DecodeError> {
    if !shape(&doc) {
        return Err(DecodeError::ObjectShape);
    }
    serde_json::from_value(doc).map_err(DecodeError::Data)
}

pub(super) fn objects(value: &Json, mut valid: impl FnMut(&Json) -> bool) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().all(|item| item.is_object() && valid(item)))
}

fn has_instance(doc: &Json) -> bool {
    doc.is_object() && doc["instance"].is_object() && binding_shapes(&doc["instance"]["bindings"])
}

fn recording_shape(doc: &Json) -> bool {
    let optional = |field: &Json| field.is_null() || binding_shapes(field);
    has_instance(doc)
        && optional(&doc["initial"])
        && objects(&doc["steps"], |step| {
            binding_shapes(&step["arguments"]) && optional(&step["destination"])
        })
}

pub(super) fn mapping_shape(doc: &Json) -> bool {
    doc.is_object()
        && objects(&doc["fields"], |_| true)
        && objects(&doc["commands"], |command| {
            objects(&command["alternatives"], |alternative| {
                binding_shapes(&alternative["when"])
                    && objects(&alternative["arguments"], |_| true)
                    && alternative["reply"].is_object()
                    && (alternative["reply"]["kind"] != "destination"
                        || objects(&alternative["reply"]["cases"], |case| {
                            value_shapes(&case["value"])
                        }))
            })
        })
}

pub(super) fn report_shape(doc: &Json) -> bool {
    if !has_instance(doc) || !doc["result"].is_object() {
        return false;
    }
    let result = &doc["result"];
    match result["status"].as_str() {
        Some("matched") => {
            let path = &result["path"];
            path.is_object()
                && binding_shapes(&path["initial"])
                && path["steps"]
                    .as_array()
                    .is_some_and(|steps| steps.len() <= RECORDING_STEP_LIMIT)
                && objects(&path["steps"], |step| {
                    binding_shapes(&step["arguments"]) && binding_shapes(&step["destination"])
                })
        }
        Some("mismatch") => {
            let observed = &result["observed"];
            let expected = &result["expected_examples"];
            observed.is_object()
                && binding_shapes(&observed["arguments"])
                && binding_shapes(&observed["fields"])
                && expected
                    .as_array()
                    .is_some_and(|items| items.len() <= EXPECTED_OBSERVATION_LIMIT)
                && objects(expected, |example| binding_shapes(&example["fields"]))
        }
        Some("unresolved") => true,
        _ => false,
    }
}
