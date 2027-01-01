//! Bounded public operands for listing and checking continuation steps.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{QueryName, Text, WorkAllowance},
};
use crate::{
    Step,
    strict_json::Strict,
    wire::continuation::{
        CONTINUATION_CHOICE_LIMIT, ContinuationArguments, ContinuationCommand, ContinuationRequest,
        decode_step_record,
    },
};

type Artifact = Text<1_048_576>;
type SelectedText = Text<65_536>;

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
struct Branch {
    source: ModelSource,
    scenario: QueryName,
    property: QueryName,
    work_limit: WorkAllowance,
    /// Exact Workbench trace JSON text, up to 1 MiB. Do not reserialize.
    trace: Artifact,
    /// Exact instance_artifact from the temporal violation.
    instance: Artifact,
    /// Number of original steps to retain.
    through: u32,
}

impl Branch {
    fn request(&self, command: ContinuationCommand) -> ContinuationRequest<'_> {
        ContinuationRequest::Continuation(ContinuationArguments {
            source: self.source.as_str().into(),
            scenario: self.scenario.as_str().into(),
            property: self.property.as_str().into(),
            work_limit: Some(self.work_limit.units()),
            trace: self.trace.as_str().into(),
            instance: self.instance.as_str().into(),
            through: self.through,
            command,
        })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ContinuationChoicesToolArguments(ChoicesInput);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ChoicesInput {
    #[serde(flatten)]
    branch: Branch,
    #[cfg_attr(feature = "report-schema", schemars(range(min = 1, max = CONTINUATION_CHOICE_LIMIT)))]
    #[serde(deserialize_with = "tool_choice_limit")]
    limit: u32,
}

impl<'de> Deserialize<'de> for ContinuationChoicesToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl ContinuationChoicesToolArguments {
    pub fn engine_request(&self) -> ContinuationRequest<'_> {
        self.0.branch.request(ContinuationCommand::Choices {
            limit: self.0.limit,
        })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ContinuationCheckToolArguments(CheckInput);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CheckInput {
    #[serde(flatten)]
    branch: Branch,
    /// Compact JSON.stringify of one complete step in report.choices, including its destination.
    #[cfg_attr(feature = "report-schema", schemars(with = "SelectedText"))]
    selected: SelectedStep,
}

impl<'de> Deserialize<'de> for ContinuationCheckToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl ContinuationCheckToolArguments {
    pub fn engine_request(&self) -> ContinuationRequest<'_> {
        self.0.branch.request(ContinuationCommand::Check {
            selected: self.0.selected.step.clone(),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(transparent)]
struct SelectedStep {
    original: SelectedText,
    #[serde(skip)]
    step: Step,
}

impl<'de> Deserialize<'de> for SelectedStep {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let original = SelectedText::deserialize(d)?;
        let text = original.as_str();
        let Strict(raw) = serde_json::from_str(text).map_err(D::Error::custom)?;
        let step = decode_step_record(&raw).map_err(D::Error::custom)?;
        if !compact_spelling(text) {
            return Err(D::Error::custom(
                "expected compact JSON.stringify text for the selected step",
            ));
        }
        Ok(Self { original, step })
    }
}

// The strict step parser already validated JSON syntax and integer types.
// Check spacing and string escapes without sorting or reconstructing keys.
fn compact_spelling(text: &str) -> bool {
    let mut bytes = text.bytes().enumerate();
    while let Some((start, byte)) = bytes.next() {
        if byte.is_ascii_whitespace() {
            return false;
        }
        if byte != b'"' {
            continue;
        }
        let end = loop {
            match bytes.next() {
                Some((index, b'"')) => break index,
                Some((_, b'\\')) => {
                    bytes.next();
                }
                Some(_) => {}
                None => return false,
            }
        };
        let token = &text[start..=end];
        if !serde_json::from_str::<String>(token)
            .and_then(|value| serde_json::to_string(&value))
            .is_ok_and(|canonical| token == canonical)
        {
            return false;
        }
    }
    true
}

fn record<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    let Strict(raw) = Strict::deserialize(d)?;
    if !raw.is_object() {
        return Err(D::Error::custom(
            "expected a continuation tool argument record",
        ));
    }
    T::deserialize(&raw).map_err(D::Error::custom)
}

fn tool_choice_limit<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let limit = u32::deserialize(d)?;
    if limit == 0 || limit as usize > CONTINUATION_CHOICE_LIMIT {
        return Err(D::Error::custom(format_args!(
            "tool continuation limit must be between 1 and {CONTINUATION_CHOICE_LIMIT}"
        )));
    }
    Ok(limit)
}
