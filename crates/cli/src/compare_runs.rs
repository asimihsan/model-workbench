use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::Path,
};

use model_workbench::{
    Binding, CanonicalRows, Diagnostic, DiagnosticKind, ExecutionMode, GenerationMode, Instance,
    QueryKind, Scope,
};
use serde::Deserialize;

use crate::{args, files, output_error};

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
    Cutoff,
}

impl Verdict {
    fn kind(self) -> Option<QueryKind> {
        Some(match self {
            Self::Holds | Self::Violation => QueryKind::Invariant,
            Self::Found | Self::Unreachable => QueryKind::Reachable,
            Self::InstanceFound | Self::InstanceNotFound => QueryKind::Structural,
            Self::Cutoff => return None,
        })
    }

    fn matches(self, kind: QueryKind) -> bool {
        self.kind().is_none_or(|family| {
            family == kind
                || (family == QueryKind::Invariant
                    && matches!(kind, QueryKind::Temporal | QueryKind::StructuralInvariant))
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

pub(crate) fn run(out: &mut impl Write, before: &Path, after: &Path) -> Result<u8, Diagnostic> {
    let read = |path: &Path| {
        let bytes = files::read(path, RESULT_LIMIT, DiagnosticKind::Input)?;
        let invalid = |error: &dyn std::fmt::Display| {
            args::input(format!("invalid result report {}: {error}", path.display()))
        };
        let report = serde_json::from_slice(&bytes).map_err(|error| invalid(&error))?;
        Run::from_report(report).map_err(|error| invalid(&error))
    };
    let before = read(before)?;
    let after = read(after)?;
    compare(out, &before, &after).map_err(output_error)?;
    Ok(0)
}

fn compare(out: &mut impl Write, before: &Run, after: &Run) -> std::io::Result<()> {
    for (name, changed) in [
        ("source_sha256", before.source_sha256 != after.source_sha256),
        (
            "engine_version",
            before.engine.version != after.engine.version,
        ),
        (
            "engine_revision",
            before.engine.revision != after.engine.revision,
        ),
        ("options", before.options != after.options),
        (
            "requested_instance",
            before.requested_instance != after.requested_instance,
        ),
    ] {
        if changed {
            writeln!(out, "changed={name}")?;
        }
    }
    writeln!(
        out,
        "before_inventory={} after_inventory={}",
        inventory(before),
        inventory(after),
    )?;
    for (side, run) in [("before", before), ("after", after)] {
        if let Some(error) = &run.setup_error {
            writeln!(
                out,
                "{side}_setup={:?} detail={:?}",
                error.kind, error.message
            )?;
        }
    }

    let selectors: BTreeSet<_> = before.rows.keys().chain(after.rows.keys()).collect();
    for selector in selectors {
        let left = before.rows.get(selector);
        let right = after.rows.get(selector);
        write!(
            out,
            "scenario={:?} property={:?}",
            selector.scenario, selector.property
        )?;
        match (left, right) {
            (None, Some(row)) => {
                let status = if before.inventory_known {
                    "only_after"
                } else {
                    "unknown_before"
                };
                write!(out, " comparison={status}")?;
                describe(out, "after", row)?;
            }
            (Some(row), None) => {
                let status = if after.inventory_known {
                    "only_before"
                } else {
                    "unknown_after"
                };
                write!(out, " comparison={status}")?;
                describe(out, "before", row)?;
            }
            (Some(left), Some(right)) => compare_rows(out, left, right)?,
            (None, None) => unreachable!("key came from at least one run"),
        }
        writeln!(out)?;
    }
    Ok(())
}

fn inventory(run: &Run) -> &'static str {
    if run.inventory_known {
        "known"
    } else {
        "unknown"
    }
}

fn compare_rows(out: &mut impl Write, left: &Row, right: &Row) -> std::io::Result<()> {
    use Verdict::Cutoff;

    let relation = match (
        left.result.as_ref().map(|row| row.verdict),
        right.result.as_ref().map(|row| row.verdict),
    ) {
        (Some(Cutoff), Some(Cutoff)) => "matching_cutoff",
        (Some(Cutoff), Some(_)) => "completed_after_cutoff",
        (Some(_), Some(Cutoff)) => "cutoff_after_completion",
        (Some(a), Some(b)) if a == b => "matching_completed",
        (Some(_), Some(_)) => "changed_verdict",
        _ if left.diagnostic.is_some() || right.diagnostic.is_some() => "diagnostic",
        _ => "unstarted",
    };
    write!(out, " comparison={relation}")?;
    describe(out, "before", left)?;
    describe(out, "after", right)?;
    if left
        .expectation
        .zip(right.expectation)
        .is_some_and(|(a, b)| a != b)
    {
        write!(out, " changed=expectation")?;
    }
    if left.kind.zip(right.kind).is_some_and(|(a, b)| a != b) {
        write!(out, " changed=kind")?;
    }
    if let (Some(left), Some(right)) = (&left.result, &right.result) {
        for (field, changed) in [
            ("scope", left.selection.scope != right.selection.scope),
            (
                "bindings",
                left.selection.bindings != right.selection.bindings,
            ),
            ("result_instance", left.instance != right.instance),
        ] {
            if changed {
                write!(out, " changed={field}")?;
            }
        }
    }
    Ok(())
}

fn describe(out: &mut impl Write, side: &str, row: &Row) -> std::io::Result<()> {
    let value = match (&row.result, &row.diagnostic) {
        (Some(result), _) => result.verdict.word(),
        (None, Some(_)) => "diagnostic",
        (None, None) => "unstarted",
    };
    write!(out, " {side}={value}")?;
    if let Some(error) = &row.diagnostic {
        write!(
            out,
            " {side}_diagnostic={:?} {side}_detail={:?}",
            error.kind, error.message
        )?;
    }
    Ok(())
}
