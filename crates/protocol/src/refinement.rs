//! Portable reports and named mappings for finite refinement checks.

mod mapping;

use std::borrow::Cow;

use serde::{Deserialize, Serialize, de};
use serde_json::Value;

use crate::{
    SelectionInfo, Witness, WorkUnits,
    strict_json::{Strict, binding_shapes},
};
pub use mapping::*;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/refinement/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RefinementSide {
    #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
    pub source_sha256: String,
    pub selection: SelectionInfo,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report<'a> {
    pub schema: Schema,
    pub concrete: RefinementSide,
    pub abstraction: RefinementSide,
    pub mapping: Cow<'a, RefinementMapping>,
    pub states: WorkUnits,
    pub named_edges: WorkUnits,
    pub initial: RefinementFailures,
    pub transitions: RefinementFailures,
    pub safety: RefinementFailures,
    pub work: WorkUnits,
    pub work_limit: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(extend(
    "required" = ["count", "first"],
    "if" = serde_json::json!({"properties": {"count": {"const": "0"}}}),
    "then" = serde_json::json!({"properties": {"first": {"type": "null"}}}),
    "else" = serde_json::json!({"properties": {"first": {"type": "object"}}})
)))]
#[serde(deny_unknown_fields)]
pub struct RefinementFailures {
    pub count: WorkUnits,
    pub first: Option<Witness>,
}

impl Report<'_> {
    pub fn rejects(&self) -> bool {
        [&self.initial, &self.transitions, &self.safety]
            .iter()
            .any(|finding| finding.count.0 != 0)
    }
}

impl Report<'static> {
    /// Read a completed report. The two source models are required to check
    /// the mapping, replay a reported failure or verify exhaustion.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        if !value.is_object()
            || !value["schema"].is_string()
            || !mapping::mapping_shape(&value["mapping"])
            || !["concrete", "abstraction"]
                .iter()
                .all(|field| side_shape(&value[*field]))
            || !["initial", "transitions", "safety"]
                .iter()
                .all(|field| failure_shape(&value[*field]))
        {
            return Err(invalid());
        }
        let report: Self = serde_json::from_value(value)?;
        if !digest(&report.concrete.source_sha256)
            || !digest(&report.abstraction.source_sha256)
            || report.states.0 == 0
            || report.states.0 > report.work.0
            || report.named_edges.0 > report.work.0
            || report.work.0 > report.work_limit.0
            || !report.initial.coherent(report.states.0)
            || !report.transitions.coherent(report.named_edges.0)
            || !report.safety.coherent(report.states.0)
            || !report
                .transitions
                .within_steps(report.states.0.min(report.named_edges.0))
            || !report
                .safety
                .within_steps((report.states.0 - 1).min(report.named_edges.0))
            || report
                .initial
                .first
                .as_ref()
                .is_some_and(|prefix| !prefix.steps.is_empty())
            || report
                .transitions
                .first
                .as_ref()
                .is_some_and(|prefix| prefix.steps.is_empty())
        {
            return Err(invalid());
        }
        Ok(report)
    }
}

impl RefinementFailures {
    fn coherent(&self, maximum: u64) -> bool {
        self.count.0 <= maximum && (self.count.0 != 0) == self.first.is_some()
    }

    fn within_steps(&self, maximum: u64) -> bool {
        self.first
            .as_ref()
            .is_none_or(|prefix| prefix.steps.len() as u64 <= maximum)
    }
}

fn side_shape(side: &Value) -> bool {
    let selection = &side["selection"];
    side.is_object()
        && selection.is_object()
        && selection["scope"].is_object()
        && binding_shapes(&selection["bindings"])
}

fn failure_shape(failure: &Value) -> bool {
    failure.is_object()
        && failure.get("first").is_some_and(|prefix| {
            prefix.is_null()
                || (prefix.is_object()
                    && binding_shapes(&prefix["initial"])
                    && prefix["steps"].as_array().is_some_and(|steps| {
                        steps.iter().all(|step| {
                            step.is_object()
                                && binding_shapes(&step["arguments"])
                                && binding_shapes(&step["destination"])
                        })
                    }))
        })
}

fn digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn invalid() -> serde_json::Error {
    de::Error::custom("inconsistent refinement report")
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Report<'static>>()
}

#[cfg(feature = "report-schema")]
pub fn mapping_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<MappingDocument>()
}
