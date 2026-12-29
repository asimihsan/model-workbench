//! Streamable records and the complete batch report.
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    io::{self, Write},
};

#[cfg(feature = "report-schema")]
use super::envelope::trace_requires_witness;
use super::{
    ArtifactPublication, BatchSelection, Check, DiagnosticReport, Engine, QueryDescription,
    RequestedOptions,
};
use crate::WorkUnits;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(rename = "Schema"))]
pub enum BatchSchema {
    #[serde(rename = "model-workbench/check-all/v2")]
    CheckAllV2,
    #[serde(rename = "model-workbench/check-selection/v1")]
    CheckSelectionV1,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<BatchSelection<'a>>,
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
    "allOf" = [trace_request_matches_rows(), selection_matches_schema()]
)))]
pub struct Envelope<'a> {
    #[serde(flatten)]
    pub header: Header<'a>,
    pub rows: Vec<Row<'a>>,
    pub totals: Totals,
}

/// Stream a v2 batch without buffering rows or retaining the header.
pub struct BatchWriter<W> {
    out: W,
    rows: RowState,
}

#[derive(Clone, Copy)]
enum RowState {
    Empty,
    Written,
    Failed,
}

impl<W: Write> BatchWriter<W> {
    /// Write the batch header and open the row array.
    pub fn begin(mut out: W, header: &Header<'_>) -> io::Result<Self> {
        let bytes = serde_json::to_vec(header)?;
        let prefix = bytes
            .strip_suffix(b"}")
            .expect("a batch header serializes to a JSON object");
        out.write_all(prefix)?;
        out.write_all(b",\"rows\":[")?;
        Ok(Self {
            out,
            rows: RowState::Empty,
        })
    }

    /// Write one complete row. If writing fails, the stream cannot be resumed.
    pub fn write_row(&mut self, row: &Row<'_>) -> io::Result<()> {
        let state = std::mem::replace(&mut self.rows, RowState::Failed);
        match state {
            RowState::Empty => {}
            RowState::Written => self.out.write_all(b",")?,
            RowState::Failed => return Err(failed_stream()),
        }
        serde_json::to_writer(&mut self.out, row)?;
        self.rows = RowState::Written;
        Ok(())
    }

    /// Deliver buffered bytes without closing the report. A flush failure
    /// leaves an incomplete stream.
    pub fn flush(&mut self) -> io::Result<()> {
        if matches!(self.rows, RowState::Failed) {
            return Err(failed_stream());
        }
        self.out
            .flush()
            .inspect_err(|_| self.rows = RowState::Failed)
    }

    /// Close the report and return the writer. The caller owns flushing it.
    pub fn finish(mut self, totals: &Totals) -> io::Result<W> {
        if matches!(self.rows, RowState::Failed) {
            return Err(failed_stream());
        }
        self.out.write_all(b"],\"totals\":")?;
        serde_json::to_writer(&mut self.out, totals)?;
        self.out.write_all(b"}")?;
        Ok(self.out)
    }
}

fn failed_stream() -> io::Error {
    io::Error::other("the batch stream previously failed")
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

#[cfg(feature = "report-schema")]
fn selection_matches_schema() -> serde_json::Value {
    serde_json::json!({
        "if": {
            "properties": {
                "schema": {"const": BatchSchema::CheckSelectionV1},
                "model": {"type": "string"}
            }
        },
        "then": {
            "properties": {"request": {
                "required": ["selection"],
                "properties": {"selection": {"type": "object"}}
            }}
        },
        "else": {
            "properties": {"request": {
                "properties": {"selection": {"type": "null"}}
            }}
        }
    })
}
