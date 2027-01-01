//! Bounded wire reports for comparing independent and shared safety traversal.

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error as _, IntoDeserializer},
};
use std::borrow::Cow;

use super::{
    BatchFilters, Check, CheckResultV2, DiagnosticReport, Evidence, QueryDescription, SolverMode,
};
use crate::{WorkUnits, strict_json::Strict};

pub const STUDY_BATCH_MAX_ROWS: usize = 8;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum StudyBatchRequest {
    StudySafetyBatch(StudyBatchArguments),
}

impl<'de> Deserialize<'de> for StudyBatchRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Strict(mut request) = Strict::deserialize(deserializer)?;
        let map = request
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a study request object"))?;
        if map
            .remove("operation")
            .as_ref()
            .and_then(serde_json::Value::as_str)
            != Some("study_safety_batch")
        {
            return Err(D::Error::custom(
                "expected the study_safety_batch operation",
            ));
        }
        StudyBatchArguments::deserialize(&request)
            .map(Self::StudySafetyBatch)
            .map_err(D::Error::custom)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StudyBatchArguments {
    pub source: String,
    #[serde(deserialize_with = "BatchFilters::deserialize_record")]
    pub filters: BatchFilters,
    pub share_safety: bool,
    #[serde(default)]
    pub include_instances: bool,
    #[serde(default = "default_solver", deserialize_with = "deserialize_solver")]
    pub solver: SolverMode,
    pub work_limit: Option<WorkUnits>,
}

fn deserialize_solver<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SolverMode, D::Error> {
    SolverMode::deserialize(String::deserialize(deserializer)?.into_deserializer())
}

fn default_solver() -> SolverMode {
    SolverMode::Exhaustive
}

#[cfg(feature = "report-schema")]
pub fn study_batch_schema() -> schemars::Schema {
    crate::report_schema::for_serialize::<StudyBatchReport<'static>>()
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

/// Interpreted row for consumers that display a single group outcome.
#[derive(Debug)]
pub enum StudyRowOutcome<'a> {
    Checked {
        result: Box<CheckResultV2<'a>>,
        instance_artifact: Option<String>,
        trace: Option<String>,
    },
    Diagnostic(DiagnosticReport<'a>),
}

impl<'a> StudyBatchRow<'a> {
    /// Interpret the distinct check and trace stages without rewriting artifacts.
    /// A failed check cannot carry a configuration or a trace.
    pub fn into_outcome(self) -> Option<StudyRowOutcome<'a>> {
        match self.check {
            Check::Error { diagnostic } => (self.trace.is_none()
                && self.instance_artifact.is_none())
            .then_some(StudyRowOutcome::Diagnostic(diagnostic)),
            Check::Checked { result } => {
                let witnessed = matches!(
                    &result.evidence,
                    Evidence::Exhaustive {
                        witness: Some(_),
                        ..
                    }
                );
                if witnessed != self.trace.is_some()
                    || (self.instance_artifact.is_some() && result.instance.is_none())
                {
                    return None;
                }
                let trace = match self.trace {
                    Some(StudyBatchTrace::Encoded { artifact }) => Some(artifact),
                    None => None,
                    Some(StudyBatchTrace::Error { diagnostic }) => {
                        return Some(StudyRowOutcome::Diagnostic(diagnostic));
                    }
                };
                Some(StudyRowOutcome::Checked {
                    result,
                    trace,
                    instance_artifact: self.instance_artifact,
                })
            }
        }
    }
}
