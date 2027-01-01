use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
};

use clap::Parser;

use model_workbench::{
    Binding, CanonicalRows, Diagnostic, DiagnosticKind, ExecutionMode, GenerationMode, Instance,
    QueryKind, Scope,
};
use serde::Deserialize;

use crate::{args, files, output_error};

mod presentation;
mod versioned;

#[derive(Parser)]
#[command(
    name = "compare-runs",
    bin_name = "model-workbench compare-runs",
    about = "Compare two saved reports",
    after_long_help = concat!(
        "Save two JSON check reports as before.json and after.json in the current directory. ",
        "The comparison shows changed options, verdicts and missing queries.\n\n",
        "Examples:\n  model-workbench compare-runs before.json after.json"
    )
)]
pub(crate) struct Arguments {
    /// Earlier single or batch check report.
    #[arg(value_name = "BEFORE")]
    before: PathBuf,
    /// Report to compare with the earlier check.
    #[arg(value_name = "AFTER")]
    after: PathBuf,
}

const RESULT_LIMIT: usize = 32 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "schema")]
enum Report {
    #[serde(rename = "model-workbench/check/v1")]
    Single {
        engine: Engine,
        source_sha256: Option<String>,
        request: SingleRequest,
        result: Option<ResultRow>,
        diagnostic: Option<RecordedDiagnostic>,
    },
    #[serde(rename = "model-workbench/check-all/v1")]
    Batch {
        engine: Engine,
        source_sha256: Option<String>,
        request: BatchRequest,
        rows: Vec<BatchRow>,
        diagnostic: Option<RecordedDiagnostic>,
        totals: Totals,
    },
    #[serde(rename = "model-workbench/check/v2")]
    SingleV2(versioned::Single),
    #[serde(rename = "model-workbench/check-all/v2")]
    BatchV2(versioned::Batch),
    #[serde(rename = "model-workbench/check-selection/v1")]
    SelectedBatch(versioned::Batch),
}

#[derive(Deserialize)]
struct Engine {
    version: String,
    revision: Option<String>,
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Selector {
    scenario: String,
    property: String,
}

#[derive(Deserialize)]
struct SingleRequest {
    #[serde(flatten)]
    selector: Selector,
    options: StoredOptions,
    instance: Option<Instance>,
}

#[derive(Deserialize)]
struct BatchRequest {
    options: StoredOptions,
}

#[derive(Deserialize, PartialEq, Eq)]
struct StoredOptions {
    solver: Option<versioned::Solver>,
    work_limit: String,
    generation: GenerationMode,
    symmetry: Option<CanonicalRows>,
    execution: ExecutionMode,
}

impl StoredOptions {
    fn validate(&self) -> Result<(), &'static str> {
        if !self.work_limit.bytes().all(|byte| byte.is_ascii_digit())
            || self.work_limit.parse::<u64>().is_err()
        {
            return Err("invalid decimal work limit");
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Totals {
    queries: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RowStatus {
    Checked,
    PublicationError,
    CheckError,
    Unstarted,
}

#[derive(Copy, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Verdict {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    #[serde(skip_deserializing)]
    NoAdmissibleConfiguration,
    Cutoff,
    #[serde(skip_deserializing)]
    Unsupported,
}

impl Verdict {
    fn kind(self) -> Option<QueryKind> {
        Some(match self {
            Self::Holds | Self::Violation => QueryKind::Invariant,
            Self::Found | Self::Unreachable => QueryKind::Reachable,
            Self::InstanceFound | Self::InstanceNotFound => QueryKind::Structural,
            Self::Cutoff | Self::NoAdmissibleConfiguration | Self::Unsupported => return None,
        })
    }

    fn matches(self, kind: QueryKind) -> bool {
        self.kind().is_none_or(|family| {
            family == kind
                || (family == QueryKind::Invariant
                    && matches!(
                        kind,
                        QueryKind::Temporal
                            | QueryKind::StructuralInvariant
                            | QueryKind::TransitionInvariant
                    ))
        })
    }

    fn word(self) -> &'static str {
        use model_workbench::Outcome;

        crate::render::verdict(match self {
            Self::Holds => Outcome::Holds,
            Self::Found => Outcome::Found,
            Self::Violation => Outcome::Violation,
            Self::Unreachable => Outcome::Unreachable,
            Self::InstanceFound => Outcome::InstanceFound,
            Self::InstanceNotFound => Outcome::InstanceNotFound,
            Self::Cutoff => Outcome::Cutoff,
            Self::NoAdmissibleConfiguration => return "no-admissible-configuration",
            Self::Unsupported => return "unsupported",
        })
    }
}

#[derive(Deserialize)]
struct Query {
    #[serde(flatten)]
    selector: Selector,
    kind: QueryKind,
    expectation: Option<Verdict>,
}

#[derive(Deserialize)]
struct BatchRow {
    query: Query,
    status: RowStatus,
    result: Option<ResultRow>,
    diagnostic: Option<RecordedDiagnostic>,
}

#[derive(Deserialize)]
struct Selection {
    #[serde(flatten)]
    selector: Selector,
    scope: Scope,
    bindings: Vec<Binding>,
}

#[derive(Deserialize)]
struct ResultRow {
    selection: Selection,
    verdict: Verdict,
    expectation: Option<Verdict>,
    instance: Option<Instance>,
    #[serde(default, skip_deserializing)]
    solver: Option<versioned::EngineKind>,
}

#[derive(Deserialize)]
struct RecordedDiagnostic {
    kind: String,
    message: String,
}

struct Run {
    engine: Engine,
    source_sha256: Option<String>,
    options: StoredOptions,
    requested_instance: Option<Instance>,
    inventory_known: bool,
    selected_batch: bool,
    setup_error: Option<RecordedDiagnostic>,
    rows: BTreeMap<Selector, Row>,
}

struct Row {
    kind: Option<QueryKind>,
    expectation: Option<Option<Verdict>>,
    result: Option<ResultRow>,
    diagnostic: Option<RecordedDiagnostic>,
}

impl Run {
    fn from_report(report: Report) -> Result<Self, &'static str> {
        match report {
            Report::SingleV2(report) => Self::from_report(report.normalize()?),
            Report::BatchV2(report) => {
                if report.has_selection() {
                    return Err("full batch cannot contain a query selection");
                }
                Self::from_report(report.normalize()?)
            }
            Report::SelectedBatch(report) => {
                let mut run = Self::from_report(report.normalize()?)?;
                run.selected_batch = true;
                Ok(run)
            }
            Report::Single {
                engine,
                source_sha256,
                request,
                result,
                diagnostic,
            } => {
                if result.is_none() && diagnostic.is_none() {
                    return Err("single check has neither a result nor a diagnostic");
                }
                request.options.validate()?;
                validate_selection(&request.selector, result.as_ref())?;
                if let Some(result) = &result
                    && let Some(expectation) = result.expectation
                    && (expectation == Verdict::Cutoff
                        || result
                            .verdict
                            .kind()
                            .is_some_and(|kind| !expectation.matches(kind)))
                {
                    return Err("invalid expectation for single-check outcome");
                }
                let row = Row {
                    kind: None,
                    expectation: result.as_ref().map(|report| report.expectation),
                    result,
                    diagnostic,
                };
                Ok(Self {
                    engine,
                    source_sha256,
                    options: request.options,
                    requested_instance: request.instance,
                    inventory_known: true,
                    selected_batch: false,
                    setup_error: None,
                    rows: BTreeMap::from([(request.selector, row)]),
                })
            }
            Report::Batch {
                engine,
                source_sha256,
                request,
                rows,
                diagnostic,
                totals,
            } => {
                request.options.validate()?;
                let inventory_known = totals.queries.is_some();
                if let Some(count) = totals.queries {
                    if count.parse::<usize>().ok() != Some(rows.len()) {
                        return Err("query count does not match report rows");
                    }
                } else if !rows.is_empty() || diagnostic.is_none() {
                    return Err("unknown query inventory requires a setup diagnostic and no rows");
                }
                let mut indexed = BTreeMap::new();
                for row in rows {
                    let expected_status = match (row.result.is_some(), row.diagnostic.is_some()) {
                        (true, false) => RowStatus::Checked,
                        (true, true) => RowStatus::PublicationError,
                        (false, true) => RowStatus::CheckError,
                        (false, false) => RowStatus::Unstarted,
                    };
                    if row.status != expected_status
                        || (row.status == RowStatus::Unstarted) != diagnostic.is_some()
                    {
                        return Err("row status disagrees with its result or setup status");
                    }
                    validate_selection(&row.query.selector, row.result.as_ref())?;
                    if row.query.expectation.is_some_and(|expectation| {
                        expectation == Verdict::Cutoff || !expectation.matches(row.query.kind)
                    }) {
                        return Err("expectation disagrees with query kind");
                    }
                    if row
                        .result
                        .as_ref()
                        .is_some_and(|result| !result.verdict.matches(row.query.kind))
                    {
                        return Err("verdict disagrees with query kind");
                    }
                    if let Some(result) = &row.result
                        && result.expectation != row.query.expectation
                    {
                        return Err("row expectation disagrees with its result");
                    }
                    let previous = indexed.insert(
                        row.query.selector,
                        Row {
                            kind: Some(row.query.kind),
                            expectation: Some(row.query.expectation),
                            result: row.result,
                            diagnostic: row.diagnostic,
                        },
                    );
                    if previous.is_some() {
                        return Err("duplicate scenario and property in report");
                    }
                }
                Ok(Self {
                    engine,
                    source_sha256,
                    options: request.options,
                    requested_instance: None,
                    inventory_known,
                    selected_batch: false,
                    setup_error: diagnostic,
                    rows: indexed,
                })
            }
        }
    }
}

fn validate_selection(selector: &Selector, result: Option<&ResultRow>) -> Result<(), &'static str> {
    if let Some(result) = result
        && &result.selection.selector != selector
    {
        return Err("result selection disagrees with its query");
    }
    Ok(())
}

pub(crate) fn run(out: &mut impl Write, request: Arguments) -> Result<u8, Diagnostic> {
    let read = |path: &Path| {
        let bytes = files::read(path, RESULT_LIMIT, DiagnosticKind::Input)?;
        let invalid = |error: &dyn std::fmt::Display| {
            args::input(format!("invalid result report {}: {error}", path.display()))
        };
        let report = serde_json::from_slice(&bytes).map_err(|error| invalid(&error))?;
        if matches!(report, Report::SelectedBatch(_)) {
            model_workbench_protocol::check::v2::Envelope::decode(&bytes)
                .map_err(|error| invalid(&error))?;
        }
        Run::from_report(report).map_err(|error| invalid(&error))
    };
    let before = read(&request.before)?;
    let after = read(&request.after)?;
    presentation::compare(out, &before, &after).map_err(output_error)?;
    Ok(0)
}
