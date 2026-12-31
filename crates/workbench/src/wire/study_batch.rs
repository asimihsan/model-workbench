//! Experimental portable entry point for the existing sequential batch planner.

use super::WireFailure;
use model_workbench_protocol::{
    WorkUnits,
    check::v2::{
        BatchFilters, Check, DiagnosticReport, QueryDescription, STUDY_BATCH_MAX_ROWS,
        SolverMode as RequestedSolver, Span, StudyBatchKind, StudyBatchReport, StudyBatchRow,
        StudyBatchTrace,
    },
};
use serde_json::Value as Json;
use std::io;

use crate::{
    BatchCheckOptions, BatchCheckPlan, CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic,
    DiagnosticKind, Document, SolverEvidence, SolverMode, encode_trace,
};

const MAX_WORK_PER_QUERY: u64 = 500_000_000;
const MAX_BATCH_WORK: u64 = 1_000_000_000;
const MAX_BATCH_ROW_BYTES: usize = 8 * 1024 * 1024;

// Preserve the original study protocol for callers that omit the solver.
pub(super) fn default_solver() -> RequestedSolver {
    RequestedSolver::Exhaustive
}

pub(super) fn execute(
    document: &Document,
    options: CheckOptions,
    filters: BatchFilters,
    share_safety: bool,
    requested: RequestedSolver,
    include_instances: bool,
) -> Result<Json, WireFailure> {
    let work_limit = options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let plan = BatchCheckPlan::prepare(
        document,
        filters,
        BatchCheckOptions {
            check: options,
            solver: Some(match requested {
                RequestedSolver::Auto => SolverMode::Auto,
                RequestedSolver::Exhaustive => SolverMode::Exhaustive,
                RequestedSolver::Owned => {
                    return Err(super::bad(
                        "shared safety does not support explicit owned solving",
                    )
                    .into());
                }
            }),
            share_safety,
            ..Default::default()
        },
    )?;
    let count = plan.selection().indices.len();
    if !(1..=STUDY_BATCH_MAX_ROWS).contains(&count) {
        return Err(super::bad(format!(
            "select 1 to {STUDY_BATCH_MAX_ROWS} declared checks for the safety batch study"
        ))
        .into());
    }
    // Automatic grouping targets behavioral safety only.
    if requested == RequestedSolver::Auto
        && (0..count).any(|index| {
            !matches!(
                plan.query(index).map(|query| query.kind),
                Some(crate::QueryKind::Invariant | crate::QueryKind::TransitionInvariant)
            )
        })
    {
        return Err(
            super::bad("automatic safety batches require only behavioral invariants").into(),
        );
    }
    if work_limit > MAX_WORK_PER_QUERY || work_limit * count as u64 > MAX_BATCH_WORK {
        return Err(super::bad(format!(
            "safety batch study supports up to {MAX_WORK_PER_QUERY} work per query and {MAX_BATCH_WORK} across queries"
        )).into());
    }

    let mut results = plan.sequential(document)?;
    let mut rows = Vec::with_capacity(count);
    let mut remaining = MAX_BATCH_ROW_BYTES;
    for (query, result) in results.by_ref() {
        let mut instance_artifact = None;
        let result = result.and_then(|report| {
            if include_instances && report.instance().is_some() {
                let bytes = crate::encode_solver_instance(&report)?;
                instance_artifact =
                    Some(String::from_utf8(bytes).expect("configuration JSON is UTF-8"));
            }
            Ok(report)
        });
        let (check, trace) = match &result {
            Ok(report) => {
                let trace = match &report.evidence {
                    SolverEvidence::Exhaustive(check) if check.witness.is_some() => {
                        Some(match encode_trace(check) {
                            Ok(bytes) => StudyBatchTrace::Encoded {
                                artifact: String::from_utf8(bytes).expect("trace JSON is UTF-8"),
                            },
                            Err(error) => StudyBatchTrace::Error {
                                diagnostic: diagnostic(&error),
                            },
                        })
                    }
                    _ => None,
                };
                (
                    Check::Checked {
                        result: Box::new(report.into()),
                    },
                    trace,
                )
            }
            Err(error) => (
                Check::Error {
                    diagnostic: diagnostic(error),
                },
                None,
            ),
        };
        let row = StudyBatchRow {
            query: QueryDescription {
                scenario: query.scenario.as_str().into(),
                property: query.property.as_str().into(),
                kind: query.kind,
                expectation: query.expectation.map(Into::into),
            },
            check,
            instance_artifact,
            trace,
        };
        let mut bytes = BoundedRow {
            limit: remaining,
            bytes: Vec::new(),
        };
        serde_json::to_writer(&mut bytes, &row).map_err(|error| {
            if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
                WireFailure::OutputBytes("safety batch rows exceed their byte limit")
            } else {
                Diagnostic::new(
                    DiagnosticKind::Evaluation,
                    format!("encode safety batch row: {error}"),
                )
                .into()
            }
        })?;
        remaining -= bytes.bytes.len();
        rows.push(
            serde_json::from_slice::<Json>(&bytes.bytes).map_err(|error| {
                Diagnostic::new(
                    DiagnosticKind::Evaluation,
                    format!("read safety batch row: {error}"),
                )
            })?,
        );
    }
    let report = StudyBatchReport {
        kind: StudyBatchKind::StudySafetyBatchV1,
        source_sha256: plan.source_sha256().into(),
        work_limit_per_query: WorkUnits(work_limit),
        share_safety_requested: share_safety,
        shared_groups: WorkUnits(results.shared_groups() as u64),
        rows,
    };
    serde_json::to_value(report).map_err(|error| {
        Diagnostic::new(
            DiagnosticKind::Evaluation,
            format!("encode safety batch: {error}"),
        )
        .into()
    })
}

fn diagnostic(error: &Diagnostic) -> DiagnosticReport<'static> {
    DiagnosticReport {
        kind: error.kind,
        message: error.message.clone().into(),
        span: error.span.as_ref().map(|span| Span {
            start: WorkUnits(span.start as u64),
            end: WorkUnits(span.end as u64),
        }),
    }
}

struct BoundedRow {
    limit: usize,
    bytes: Vec<u8>,
}

impl io::Write for BoundedRow {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit - self.bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
