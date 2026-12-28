//! Read streamed v2 batch reports and their per-query publication receipts.

use serde::Deserialize;

use super::super::{
    BatchRequest, BatchRow, Engine, Query, RecordedDiagnostic, Report, RowStatus, Selector,
    StoredOptions, Totals,
};
use super::{ArtifactPublication, Check, ResultV2, expectation, present};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WorkLimitScope {
    PerQuery,
}

#[derive(Deserialize)]
struct BatchOptions {
    #[serde(rename = "work_limit_scope")]
    _scope: WorkLimitScope,
    #[serde(flatten)]
    options: StoredOptions,
    #[serde(default)]
    save_traces: bool,
    selection: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Row {
    query: model_workbench::QueryDescription,
    #[serde(flatten)]
    check: Check,
    #[serde(default, deserialize_with = "present")]
    trace: Option<ArtifactPublication>,
}

#[derive(Deserialize)]
pub(in crate::compare_runs) struct Batch {
    engine: Engine,
    source_sha256: Option<String>,
    request: BatchOptions,
    rows: Vec<Row>,
    diagnostic: Option<RecordedDiagnostic>,
    totals: Totals,
}

impl Batch {
    pub(in crate::compare_runs) fn has_selection(&self) -> bool {
        self.request.selection.is_some()
    }

    pub(in crate::compare_runs) fn normalize(self) -> Result<Report, &'static str> {
        if self.diagnostic.is_some() != self.totals.queries.is_none() {
            return Err("v2 batch setup diagnostic disagrees with its query inventory");
        }
        let rows = self
            .rows
            .into_iter()
            .map(|row| {
                if self.request.save_traces != row.trace.is_some() {
                    return Err("v2 batch trace receipt disagrees with the request");
                }
                let trace_error = row.trace.map(|receipt| {
                    receipt.diagnostic(
                        row.check.result.as_ref().is_some_and(ResultV2::has_trace),
                        "v2 batch trace publication disagrees with the checked witness or has an invalid digest",
                    )
                }).transpose()?.flatten();
                let (result, diagnostic) = row.check.normalize(
                    self.source_sha256.as_deref(),
                    &self.request.options,
                    false,
                )?;
                let diagnostic = diagnostic.or(trace_error);
                Ok(BatchRow {
                    query: Query {
                        selector: Selector {
                            scenario: row.query.scenario,
                            property: row.query.property,
                        },
                        kind: row.query.kind,
                        expectation: row.query.expectation.map(expectation),
                    },
                    status: match (result.is_some(), diagnostic.is_some()) {
                        (true, false) => RowStatus::Checked,
                        (true, true) => RowStatus::PublicationError,
                        _ => RowStatus::CheckError,
                    },
                    result,
                    diagnostic,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        Ok(Report::Batch {
            engine: self.engine,
            source_sha256: self.source_sha256,
            request: BatchRequest {
                options: self.request.options,
            },
            rows,
            diagnostic: self.diagnostic,
            totals: self.totals,
        })
    }
}
