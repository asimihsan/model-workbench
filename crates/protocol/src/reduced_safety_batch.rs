//! Streamable evidence for batches that explicitly request safety reduction.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    io::{self, Write},
};

use serde::{Deserialize, Serialize};

use crate::{
    WorkUnits,
    check::v2::{
        ArtifactPublication, BatchSelection, DiagnosticKind, DiagnosticReport, Engine, Judgement,
        QueryDescription, QueryKind, Totals, WorkLimitScope, validate_diagnostic,
    },
    configuration::valid_digest,
    reduced_safety::{
        AtomClass, BindingExecution, BindingStrategy, Check, EmptyCacheExecution, EmptyCacheLimits,
        Verdict, consistent_analysis_limit, consistent_bindings, consistent_cache,
        consistent_check, valid_cache_request, valid_classes,
    },
    row_stream::RowStream,
};

const REPORT_BYTE_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/reduced-safety-batch/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Request<'a> {
    pub work_limit_scope: WorkLimitScope,
    pub work_limit: WorkUnits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis_work_limit: Option<WorkUnits>,
    pub classes: Vec<AtomClass<'a>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding_strategy: Option<BindingStrategy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_cache_limits: Option<EmptyCacheLimits>,
    pub share_safety: bool,
    pub save_traces: bool,
    pub selection: Option<BatchSelection<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Header<'a> {
    pub schema: Schema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub model: Option<Cow<'a, str>>,
    pub request: Request<'a>,
    pub diagnostic: Option<DiagnosticReport<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Row<'a> {
    pub query: QueryDescription<'a>,
    pub check: Check<'a>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding_execution: Option<BindingExecution>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_cache_execution: Option<EmptyCacheExecution>,
    pub trace: Option<ArtifactPublication<'a>>,
}

impl Row<'_> {
    /// Add this row's outcome to the common batch counters.
    pub fn record(&self, totals: &mut Totals) {
        match &self.check {
            Check::Checked { result } => {
                if matches!(result.verdict, Verdict::Cutoff { .. }) {
                    totals.cutoffs.0 += 1;
                } else {
                    totals.completed.0 += 1;
                    match (result.judgement, result.verdict) {
                        (Some(Judgement::Met), _) | (None, Verdict::Holds) => totals.passed.0 += 1,
                        _ => totals.failed.0 += 1,
                    }
                }
            }
            Check::Error { diagnostic } => match diagnostic.kind {
                DiagnosticKind::NoInstance => {
                    totals.completed.0 += 1;
                    totals.no_admissible_configuration.0 += 1;
                }
                DiagnosticKind::Cutoff => {
                    totals.diagnostics.0 += 1;
                    totals.cutoffs.0 += 1;
                }
                _ => totals.diagnostics.0 += 1,
            },
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Envelope<'a> {
    #[serde(flatten)]
    pub header: Header<'a>,
    pub rows: Vec<Row<'a>>,
    pub totals: Totals,
}

impl Envelope<'static> {
    /// Decode a bounded complete report and check the evidence relationships.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > REPORT_BYTE_LIMIT {
            return Err(serde::de::Error::custom(
                "reduced safety batch exceeds its byte limit",
            ));
        }
        let crate::strict_json::Strict(value) = serde_json::from_slice(bytes)?;
        let report = Self::deserialize(&value)?;
        if serde_json::to_value(&report)? != value || !report.is_consistent() {
            return Err(serde::de::Error::custom(
                "inconsistent reduced safety batch",
            ));
        }
        Ok(report)
    }

    fn is_consistent(&self) -> bool {
        let header = &self.header;
        let source = header.source_sha256.as_deref();
        let options = &header.request;
        if source.is_some_and(|digest| !valid_digest(digest))
            || (options.share_safety && !options.classes.is_empty())
            || (options.binding_strategy.is_some() && options.classes.is_empty())
            || !valid_cache_request(
                options.empty_cache_limits,
                options.binding_strategy,
                &options.classes,
            )
        {
            return false;
        }
        if let Some(diagnostic) = &header.diagnostic {
            return validate_diagnostic(diagnostic).is_ok()
                && header.model.is_none()
                && options.selection.is_none()
                && self.rows.is_empty()
                && self.totals == Totals::default();
        }
        if source.is_none() || header.model.as_deref().is_none_or(str::is_empty) {
            return false;
        }
        if let Some(selection) = &options.selection {
            let Ok(selected) = selection.filters.select(&selection.declared) else {
                return false;
            };
            if selection.filters.is_empty()
                || selection.missing_combinations != selected.missing_combinations
                || !selected
                    .indices
                    .iter()
                    .map(|&index| &selection.declared[index])
                    .eq(self.rows.iter().map(|row| &row.query))
            {
                return false;
            }
        }
        let mut totals = Totals {
            queries: Some(WorkUnits(self.rows.len() as u64)),
            ..Totals::default()
        };
        let classes_valid = valid_classes(&options.classes);
        let mut checked = BTreeSet::new();
        for row in &self.rows {
            if row.query.scenario.is_empty()
                || row.query.property.is_empty()
                || !checked.insert((&*row.query.scenario, &*row.query.property))
                || options.save_traces != row.trace.is_some()
                || !consistent_cache(
                    &row.check,
                    options.empty_cache_limits,
                    row.empty_cache_execution,
                    row.binding_execution.as_ref(),
                )
                || !consistent_bindings(
                    &row.check,
                    options.binding_strategy,
                    &options.classes,
                    row.binding_execution.as_ref(),
                )
                || !consistent_analysis_limit(
                    &row.check,
                    options.work_limit,
                    options.analysis_work_limit,
                    options.classes.is_empty(),
                )
                || !consistent_check(
                    &row.check,
                    row.trace.as_ref(),
                    options.work_limit,
                    classes_valid,
                )
            {
                return false;
            }
            if let Check::Checked { result } = &row.check
                && (row.query.kind != QueryKind::Invariant
                    || result.expectation != row.query.expectation)
            {
                return false;
            }
            row.record(&mut totals);
        }
        self.totals == totals
    }
}

/// Write reduced rows in source order without retaining the complete report.
pub struct BatchWriter<W>(RowStream<W>);

impl<W: Write> BatchWriter<W> {
    pub fn begin(out: W, header: &Header<'_>) -> io::Result<Self> {
        RowStream::begin(out, header, "rows").map(Self)
    }

    pub fn write_row(&mut self, row: &Row<'_>) -> io::Result<()> {
        self.0.write_row(row)
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }

    pub fn finish(self, totals: &Totals) -> io::Result<W> {
        self.0.finish(totals)
    }
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Envelope<'static>>()
}
