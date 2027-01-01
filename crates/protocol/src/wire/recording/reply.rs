use serde::Serialize;

use crate::recording::{RecordingCheck, operations::OperationRecordingCheck};

pub const RECORDING_CHECK_PRESENTATION: bool = true;
pub const RECORDING_RESPONSE_PRESENTATION: bool = false;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum CheckedRecording {
    Observation(RecordingCheck),
    Operation(OperationRecordingCheck),
}

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<super::RecordingRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({
            "check_recording": RECORDING_CHECK_PRESENTATION,
            "recording_response": RECORDING_RESPONSE_PRESENTATION,
            "recording_continuation": RECORDING_RESPONSE_PRESENTATION,
        }),
    );
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn check_reply_schema() -> schemars::Schema {
    use serde_json::Value;

    let mut schema = super::super::closed_reply_schema::<CheckedRecording>(&[
        "RecordingCheck",
        "OperationRecordingCheck",
        "ComparedObservation",
        "ObservationCandidate",
    ]);
    let outcomes = schema
        .as_object_mut()
        .and_then(|schema| schema.get_mut("$defs"))
        .and_then(|defs| defs.pointer_mut("/RecordingOutcome/oneOf"))
        .and_then(Value::as_array_mut)
        .expect("recorded observation report alternatives");
    for outcome in outcomes {
        outcome["additionalProperties"] = Value::Bool(false);
    }
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn response_reply_schema() -> schemars::Schema {
    reply_with_kind::<crate::recording::RecordingResponse>(
        "RecordingResponse",
        "recording_response",
    )
}

#[cfg(feature = "report-schema")]
pub(crate) fn continuation_reply_schema() -> schemars::Schema {
    reply_with_kind::<crate::recording::RecordingContinuation>(
        "RecordingContinuation",
        "recording_continuation",
    )
}

#[cfg(feature = "report-schema")]
fn reply_with_kind<T: schemars::JsonSchema>(definition: &str, kind: &str) -> schemars::Schema {
    let mut schema = crate::report_schema::for_serialize::<super::super::WireReply<T>>();
    let definitions = schema
        .as_object_mut()
        .and_then(|schema| schema.get_mut("$defs"))
        .expect("recording reply schema definitions");
    let field = definitions
        .pointer_mut(&format!("/{definition}/properties/kind"))
        .expect("recording reply discriminator");
    *field = serde_json::json!({"type": "string", "const": kind});
    definitions
        .as_object_mut()
        .expect("definitions object")
        .remove("RecordingResponseKind");
    schema
}
