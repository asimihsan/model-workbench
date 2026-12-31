//! Bounded wire reports for comparing independent and shared safety traversal.

use serde::{Deserialize, Serialize};
use std::borrow::Cow;

use super::{Check, DiagnosticReport, QueryDescription};
use crate::WorkUnits;

pub const STUDY_BATCH_MAX_ROWS: usize = 8;

#[cfg(feature = "report-schema")]
pub fn study_batch_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<StudyBatchReport<'static>>()
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum StudyBatchKind {
    StudySafetyBatchV1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StudyBatchReport<'a, Row = StudyBatchRow<'a>> {
    pub kind: StudyBatchKind,
    pub source_sha256: Cow<'a, str>,
    pub work_limit_per_query: WorkUnits,
    pub share_safety_requested: bool,
    pub shared_groups: WorkUnits,
    #[cfg_attr(feature = "report-schema", schemars(length(min = 1, max = 8)))]
    pub rows: Vec<Row>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StudyBatchRow<'a> {
    pub query: QueryDescription<'a>,
    pub check: Check<'a>,
    /// Exact saved configuration for a caller requesting reusable evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_artifact: Option<String>,
    pub trace: Option<StudyBatchTrace<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum StudyBatchTrace<'a> {
    Encoded { artifact: String },
    Error { diagnostic: DiagnosticReport<'a> },
}
