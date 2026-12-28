//! Version 1 batch comparison report and its shared allowance.

use std::{borrow::Cow, collections::BTreeSet};

use serde::{Deserialize, Serialize, de};

use super::{Mode, Origin, ReplayState, Report, ReportStatus, TracePublication, report::digest};
use crate::{
    WorkUnits,
    check::v2::{DiagnosticKind, DiagnosticReport, Engine},
    strict_json::Strict,
};

pub const MAX_CONTRAST_ALTERNATIVES: usize = 16;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum BatchSchema {
    #[serde(rename = "model-workbench/contrast-batch/v1")]
    ContrastBatchV1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BatchRowStatus {
    Complete,
    Error,
    Cutoff,
    Unstarted,
}

impl From<ReportStatus> for BatchRowStatus {
    fn from(status: ReportStatus) -> Self {
        match status {
            ReportStatus::Complete => Self::Complete,
            ReportStatus::Error => Self::Error,
            ReportStatus::Cutoff => Self::Cutoff,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ReportedRow<'a, R> {
    pub contrast: R,
    pub publication_error: Option<DiagnosticReport<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BatchRow<'a, R> {
    pub alternative: Cow<'a, str>,
    pub status: BatchRowStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<DiagnosticReport<'a>>,
    #[serde(flatten)]
    pub reported: Option<ReportedRow<'a, R>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BatchReport<'a, R = Report<'a>> {
    pub schema: BatchSchema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub original_source_sha256: Option<Cow<'a, str>>,
    pub baseline: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub work_limit: WorkUnits,
    pub known_work: WorkUnits,
    pub work_is_lower_bound: bool,
    pub status: ReportStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<DiagnosticReport<'a>>,
    pub rows: Vec<BatchRow<'a, R>>,
}

impl BatchReport<'static> {
    /// Decode a batch and check that its rows agree on source and budget.
    /// This does not verify the models or their replay evidence.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        let raw_rows = value["rows"].as_array().ok_or_else(invalid)?;
        if raw_rows.len() > MAX_CONTRAST_ALTERNATIVES
            || raw_rows.iter().any(|row| {
                let has_report = row.get("contrast").is_some();
                has_report != row.get("publication_error").is_some()
                    || (has_report
                        && (row["contrast"].is_null() || row.get("diagnostic").is_some()))
                    || (row["status"] == "unstarted"
                        && (has_report || row.get("diagnostic").is_some()))
            })
        {
            return Err(invalid());
        }
        let source_type = serde_json::from_value::<BatchReport<'static, serde_json::Value>>(value)?;
        let BatchReport {
            schema,
            engine,
            source_sha256,
            original_source_sha256,
            baseline,
            property,
            work_limit,
            known_work,
            work_is_lower_bound,
            status,
            diagnostic,
            rows,
        } = source_type;
        let rows = rows
            .into_iter()
            .map(|row| {
                let reported = row
                    .reported
                    .map(|payload| {
                        Ok::<_, serde_json::Error>(ReportedRow {
                            contrast: Report::decode(&serde_json::to_vec(&payload.contrast)?)?,
                            publication_error: payload.publication_error,
                        })
                    })
                    .transpose()?;
                Ok::<_, serde_json::Error>(BatchRow {
                    alternative: row.alternative,
                    status: row.status,
                    diagnostic: row.diagnostic,
                    reported,
                })
            })
            .collect::<Result<_, _>>()?;
        let batch = Self {
            schema,
            engine,
            source_sha256,
            original_source_sha256,
            baseline,
            property,
            work_limit,
            known_work,
            work_is_lower_bound,
            status,
            diagnostic,
            rows,
        };
        batch.validate()?;
        Ok(batch)
    }

    fn validate(&self) -> Result<(), serde_json::Error> {
        if [&self.source_sha256, &self.original_source_sha256]
            .into_iter()
            .flatten()
            .any(|value| !digest(value))
        {
            return Err(invalid());
        }
        if let Some(error) = &self.diagnostic {
            if self.rows.is_empty()
                && self.known_work.0 == 0
                && !self.work_is_lower_bound
                && self.status == diagnostic_status(error)
            {
                return Ok(());
            }
            return Err(invalid());
        }
        if self.rows.is_empty() || self.source_sha256.is_none() {
            return Err(invalid());
        }
        let mut remaining = self.work_limit.0;
        let mut unknown = false;
        let mut incomplete = false;
        let mut failed = false;
        let mut unique = BTreeSet::new();
        let mut baseline_trace = None;
        let mut trace_options = None;
        for row in &self.rows {
            if row.alternative == self.baseline || !unique.insert(row.alternative.as_ref()) {
                return Err(invalid());
            }
            if remaining == 0 || unknown {
                if row.status != BatchRowStatus::Unstarted
                    || row.diagnostic.is_some()
                    || row.reported.is_some()
                {
                    return Err(invalid());
                }
                incomplete = true;
                continue;
            }
            match (&row.diagnostic, &row.reported) {
                (Some(error), None)
                    if row.status == BatchRowStatus::from(diagnostic_status(error)) =>
                {
                    unknown = error.kind == DiagnosticKind::Cutoff;
                    incomplete |= unknown;
                    failed |= !unknown;
                }
                (None, Some(payload)) => {
                    let report = &payload.contrast;
                    if !self.matches_report(row, payload, remaining) {
                        return Err(invalid());
                    }
                    let options = (
                        report.request.observables.as_ref(),
                        report.request.trace_publication_requested,
                    );
                    if *trace_options.get_or_insert(options) != options
                        || (baseline_trace.is_some()
                            && report.request.baseline_origin != Origin::Supplied)
                    {
                        return Err(invalid());
                    }
                    if let Some(side) = &report.baseline
                        && let ReplayState::Verified { sha256, .. } = &side.replay.state
                        && *baseline_trace.get_or_insert(sha256.as_ref()) != sha256.as_ref()
                    {
                        return Err(invalid());
                    }
                    remaining = remaining.checked_sub(report.work.0).ok_or_else(invalid)?;
                    unknown = report.work_is_lower_bound;
                    incomplete |= report.status == ReportStatus::Cutoff;
                    failed |=
                        report.status == ReportStatus::Error || payload.publication_error.is_some();
                }
                _ => return Err(invalid()),
            }
        }
        let status = if failed {
            ReportStatus::Error
        } else if incomplete {
            ReportStatus::Cutoff
        } else {
            ReportStatus::Complete
        };
        if self.known_work.0 != self.work_limit.0 - remaining
            || self.work_is_lower_bound != unknown
            || self.status != status
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn matches_report(
        &self,
        row: &BatchRow<'_, Report<'_>>,
        payload: &ReportedRow<'_, Report<'_>>,
        remaining: u64,
    ) -> bool {
        let report = &payload.contrast;
        let source = report
            .request
            .derived_source
            .as_ref()
            .and_then(|source| source.baseline_source_sha256.as_deref());
        let failed_publication = [&report.baseline, &report.alternative]
            .into_iter()
            .flatten()
            .find_map(|side| match &side.replay.publication {
                TracePublication::Failed { diagnostic } => Some(diagnostic),
                _ => None,
            });
        report.engine.revision == self.engine.revision
            && report.engine.version == self.engine.version
            && report.source_sha256 == self.source_sha256
            && report.request.derived_source.is_some() == self.original_source_sha256.is_some()
            && source == self.original_source_sha256.as_deref()
            && report.request.mode == Mode::Behavior
            && !report.request.instance_requested
            && report.request.instance.is_none()
            && report.request.property == self.property
            && report.request.baseline == self.baseline
            && report.request.alternative == row.alternative
            && report.request.work_limit.0 == remaining
            && report.baseline.is_some()
            && report.alternative.is_some()
            && report.diagram.is_none()
            && row.status == BatchRowStatus::from(report.status)
            && payload.publication_error.as_ref() == failed_publication
    }
}

fn invalid() -> serde_json::Error {
    de::Error::custom("inconsistent batch contrast report")
}

fn diagnostic_status(error: &DiagnosticReport<'_>) -> ReportStatus {
    if error.kind == DiagnosticKind::Cutoff {
        ReportStatus::Cutoff
    } else {
        ReportStatus::Error
    }
}

#[cfg(feature = "report-schema")]
pub fn batch_schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<BatchReport<'static>>()
}
