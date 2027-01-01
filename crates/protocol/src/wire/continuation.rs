//! Portable operands for branching from one exact temporal trace.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{
    Step, WorkUnits,
    strict_json::{Strict, binding_shapes},
};

mod reply;
pub use reply::*;

/// Maximum number of exact destinations returned by one request.
pub const CONTINUATION_CHOICE_LIMIT: usize = 64;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum ContinuationRequest<'a> {
    Continuation(ContinuationArguments<'a>),
}

impl<'de> Deserialize<'de> for ContinuationRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(mut input) = Strict::deserialize(d)?;
        let fields = input
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a continuation request object"))?;
        let operation = fields.remove("operation");
        if operation.as_ref().and_then(serde_json::Value::as_str) != Some("continuation") {
            return Err(D::Error::custom("expected the continuation operation"));
        }
        ContinuationArguments::deserialize(&input)
            .map(Self::Continuation)
            .map_err(D::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ContinuationArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub instance: Cow<'a, str>,
    pub trace: Cow<'a, str>,
    pub through: u32,
    #[serde(deserialize_with = "command_record")]
    pub command: ContinuationCommand,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_limit: Option<WorkUnits>,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContinuationCommand {
    Choices {
        #[cfg_attr(feature = "report-schema", schemars(range(max = CONTINUATION_CHOICE_LIMIT)))]
        #[serde(deserialize_with = "choice_limit")]
        limit: u32,
    },
    Check {
        #[serde(deserialize_with = "selected_step")]
        selected: Step,
    },
}

fn command_record<'de, D: Deserializer<'de>>(d: D) -> Result<ContinuationCommand, D::Error> {
    let Strict(input) = Strict::deserialize(d)?;
    if !input.is_object() {
        return Err(D::Error::custom("expected a continuation command object"));
    }
    ContinuationCommand::deserialize(&input).map_err(D::Error::custom)
}

fn choice_limit<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let limit = u32::deserialize(d)?;
    if limit as usize > CONTINUATION_CHOICE_LIMIT {
        return Err(D::Error::custom(format_args!(
            "continuation choice limit exceeds {CONTINUATION_CHOICE_LIMIT}"
        )));
    }
    Ok(limit)
}

fn selected_step<'de, D: Deserializer<'de>>(d: D) -> Result<Step, D::Error> {
    let Strict(step) = Strict::deserialize(d)?;
    decode_step_record(&step).map_err(D::Error::custom)
}

pub(crate) fn decode_step_record(step: &serde_json::Value) -> Result<Step, serde_json::Error> {
    if !step.is_object()
        || !binding_shapes(&step["arguments"])
        || !binding_shapes(&step["destination"])
    {
        return Err(serde_json::Error::custom(
            "expected selected step and bindings as JSON records",
        ));
    }
    Step::deserialize(step)
}
