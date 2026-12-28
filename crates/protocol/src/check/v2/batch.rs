//! Streamable records and the complete batch report.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[cfg(feature = "report-schema")]
use super::envelope::trace_requires_witness;
use super::{
    ArtifactPublication, Check, DiagnosticReport, Engine, QueryDescription, RequestedOptions,
};
use crate::WorkUnits;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(rename = "Schema"))]
pub enum BatchSchema {
    #[serde(rename = "model-workbench/check-all/v2")]
    CheckAllV2,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum WorkLimitScope {
    #[serde(rename = "per_query")]
    PerQuery,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BatchRequest<'a> {
    pub work_limit_scope: WorkLimitScope,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub save_traces: bool,
    #[serde(flatten)]
    pub options: RequestedOptions<'a>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Header<'a> {
    pub schema: BatchSchema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub model: Option<Cow<'a, str>>,
    pub request: BatchRequest<'a>,
    pub diagnostic: Option<DiagnosticReport<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(extend(
    "not" = serde_json::json!({"required": ["result", "diagnostic"]}),
    "allOf" = [trace_requires_witness()]
)))]
pub struct Row<'a> {
    pub query: QueryDescription<'a>,
    #[serde(flatten)]
    pub check: Check<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<ArtifactPublication<'a>>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Totals {
    pub queries: Option<WorkUnits>,
    pub completed: WorkUnits,
    pub passed: WorkUnits,
    pub failed: WorkUnits,
    pub cutoffs: WorkUnits,
    pub diagnostics: WorkUnits,
    pub no_admissible_configuration: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(extend(
    "if" = serde_json::json!({"required": ["diagnostic"], "properties": {"diagnostic": {"type": "object"}}}),
    "then" = serde_json::json!({"properties": {"rows": {"maxItems": 0}}}),
    "allOf" = [trace_request_matches_rows()]
)))]
pub struct Envelope<'a> {
    #[serde(flatten)]
    pub header: Header<'a>,
    pub rows: Vec<Row<'a>>,
    pub totals: Totals,
}

#[cfg(feature = "report-schema")]
fn trace_request_matches_rows() -> serde_json::Value {
    serde_json::json!({
        "if": {
            "required": ["request"],
            "properties": {"request": {
                "required": ["save_traces"],
                "properties": {"save_traces": {"const": true}}
            }}
        },
        "then": {"properties": {"rows": {"items": {"required": ["trace"]}}}},
        "else": {"properties": {"rows": {"items": {"not": {"required": ["trace"]}}}}}
    })
}
