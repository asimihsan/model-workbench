use std::{io::Write, path::Path};

use model_workbench::{
    CheckOptions, CheckReport, CutoffProgress, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind,
    Instance, InvariantProgress,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{files, output_error, render};

pub(crate) struct Check<'a> {
    scenario: &'a str,
    property: &'a str,
    options: &'a CheckOptions,
    progress_requested: bool,
    instance_requested: bool,
    pub(crate) ad_hoc: bool,
    pub(crate) baseline_source_sha256: Option<String>,
    pub(crate) source_sha256: Option<String>,
    pub(crate) requested_instance: Option<Instance>,
    pub(crate) trace: Value,
    pub(crate) configuration: Value,
    pub(crate) diagram: Value,
}

impl<'a> Check<'a> {
    pub(crate) fn new(
        scenario: &'a str,
        property: &'a str,
        options: &'a CheckOptions,
        progress_requested: bool,
        instance_requested: bool,
    ) -> Self {
        Self {
            scenario,
            property,
            options,
            progress_requested,
            instance_requested,
            ad_hoc: false,
            baseline_source_sha256: None,
            source_sha256: None,
            requested_instance: None,
            trace: Value::Null,
            configuration: Value::Null,
            diagram: Value::Null,
        }
    }

    pub(crate) fn write(
        self,
        mut out: impl Write,
        report: Option<(&CheckReport, Option<&CutoffProgress>)>,
        error: Option<&Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let document = json!({
            "schema": "model-workbench/check/v1",
            "engine": engine(),
            "source_sha256": self.source_sha256,
            "request": {
                "scenario": self.scenario,
                "property": self.property,
                "ad_hoc": self.ad_hoc,
                "baseline_source_sha256": self.baseline_source_sha256,
                "instance": self.requested_instance,
                "instance_requested": self.instance_requested,
                "progress_requested": self.progress_requested,
                "options": options(self.options),
            },
            "result": report.map(|(report, progress)| report_json(report, progress)),
            "diagnostic": error.map(diagnostic),
            "evidence": report.map(|_| json!({
                "trace": self.trace,
                "instance": self.configuration,
                "diagram": self.diagram,
            })),
        });
        serde_json::to_writer(&mut out, &document).map_err(|error| output_error(error.into()))?;
        writeln!(out).map_err(output_error)
    }
}

/// Report the identity of bounded bytes even when they cannot be prepared.
pub(crate) fn source(
    path: &Path,
    digest: Option<&mut Option<String>>,
) -> Result<model_workbench::Document, Diagnostic> {
    let Some(digest) = digest else {
        return files::source(path);
    };
    let bytes = files::source_bytes(path)?;
    let document = files::prepare_source(path, &bytes);
    *digest = Some(document.as_ref().map_or_else(
        |_| sha256(&bytes),
        |document| document.source_sha256().to_owned(),
    ));
    document
}

pub(crate) fn engine() -> Value {
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "revision": option_env!("MODEL_WORKBENCH_REVISION"),
    })
}

fn options(options: &CheckOptions) -> Value {
    json!({
        "work_limit": options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT).to_string(),
        "generation": options.generation,
        "symmetry": options.symmetry,
        "execution": options.execution,
    })
}

/// Streams rows so repeated selections do not have to be retained until completion.
pub(crate) struct Batch {
    first: bool,
}

impl Batch {
    pub(crate) fn begin(
        mut out: impl Write,
        policy: &CheckOptions,
        source_sha256: Option<&str>,
        model: Option<&str>,
        trace_requested: bool,
        error: Option<&Diagnostic>,
    ) -> Result<Self, Diagnostic> {
        let header = json!({
            "schema": "model-workbench/check-all/v1",
            "engine": engine(),
            "source_sha256": source_sha256,
            "model": model,
            "request": {
                "work_limit_scope": "per_query",
                "options": options(policy),
                "trace_requested": trace_requested,
            },
            "diagnostic": error.map(diagnostic),
        });
        let mut bytes = serde_json::to_vec(&header).map_err(|error| output_error(error.into()))?;
        bytes.pop();
        out.write_all(&bytes).map_err(output_error)?;
        out.write_all(b",\"rows\":[").map_err(output_error)?;
        Ok(Self { first: true })
    }

    pub(crate) fn row(
        &mut self,
        mut out: impl Write,
        query: &model_workbench::QueryDescription,
        report: Option<&CheckReport>,
        error: Option<&Diagnostic>,
        trace: Option<Value>,
    ) -> Result<(), Diagnostic> {
        if !self.first {
            out.write_all(b",").map_err(output_error)?;
        }
        self.first = false;
        let row = json!({
            "query": {
                "scenario": query.scenario,
                "property": query.property,
                "kind": query.kind,
                "expectation": query.expectation.map(|expect| render::verdict(expect.outcome())),
            },
            "status": match (report, error) {
                (Some(_), Some(_)) => "publication_error",
                (Some(_), None) => "checked",
                (None, Some(_)) => "check_error",
                (None, None) => "unstarted",
            },
            "result": report.map(|report| report_json(report, None)),
            "diagnostic": error.map(diagnostic),
            "trace": trace,
        });
        serde_json::to_writer(&mut out, &row).map_err(|error| output_error(error.into()))
    }

    pub(crate) fn finish(
        self,
        mut out: impl Write,
        queries: Option<usize>,
        tally: &crate::exit::Tally,
    ) -> Result<(), Diagnostic> {
        let totals = json!({
            "queries": queries.map(|n| n.to_string()),
            "completed": tally.completed.to_string(),
            "work_cutoffs": tally.work_cutoffs.to_string(),
            "check_diagnostics": tally.check_diagnostics.to_string(),
            "publication_errors": (tally.errors - tally.check_diagnostics).to_string(),
            "unstarted": tally.unstarted.to_string(),
            "ok": tally.passed.to_string(),
            "failed": tally.failed.to_string(),
            "with_expect": tally.expected.to_string(),
        });
        out.write_all(b"],\"totals\":").map_err(output_error)?;
        serde_json::to_writer(&mut out, &totals).map_err(|error| output_error(error.into()))?;
        writeln!(out, "}}").map_err(output_error)
    }
}

pub(crate) struct SavedTrace {
    pub(crate) name: String,
    pub(crate) sha256: Option<String>,
}

pub(crate) fn batch_trace(
    requested: bool,
    saved: &Result<Option<SavedTrace>, Diagnostic>,
) -> Value {
    if let Ok(Some(trace)) = saved {
        json!({"status": "saved", "name": trace.name, "sha256": trace.sha256})
    } else {
        evidence(requested, saved)
    }
}

pub(crate) fn report_json(report: &CheckReport, progress: Option<&CutoffProgress>) -> Value {
    let stats = report.stats;
    json!({
        "selection": {
            "model": report.selection.model,
            "scenario": report.selection.scenario,
            "property": report.selection.property,
            "scope": report.selection.scope,
            "bindings": report.selection.bindings,
        },
        "verdict": render::verdict(report.outcome),
        "expectation": report.expectation.map(|item| render::verdict(item.outcome())),
        "judgement": report.judgement().map(render::judgement),
        "generation": report.engine,
        "coverage": report.coverage,
        "execution": report.execution,
        "instance": report.instance,
        "has_witness": report.witness.is_some(),
        "stats": {
            "work": stats.work.to_string(),
            "structural_work": stats.structural_work.to_string(),
            "transition_work": stats.transition_work.to_string(),
            "candidates_started": stats.candidates_started.to_string(),
            "admissible_instances": stats.admissible_instances.to_string(),
            "states": stats.states.to_string(),
            "named_edges": stats.named_edges.to_string(),
        },
        "progress": progress.map(|progress| match progress {
            CutoffProgress::Invariant(snapshot) => invariant_progress(snapshot),
            CutoffProgress::Temporal(phase) => json!({
                "kind": "temporal_cutoff",
                "phase": render::temporal_phase(*phase),
                "graph_complete": phase.graph_complete(),
            }),
        }),
    })
}

fn invariant_progress(progress: &InvariantProgress) -> Value {
    json!({
        "kind": "invariant_cutoff",
        "completed_instances": progress.completed_instances.to_string(),
        "active": progress.active.as_ref().map(|active| json!({
            "initial_states_complete": active.initial_states_complete,
            "discovered": active.discovered.to_string(),
            "predicate_checked": active.predicate_checked.to_string(),
            "fully_expanded": active.fully_expanded.to_string(),
            "waiting": active.waiting.to_string(),
            "partial_source": active.partial_source.map(|source| json!({
                "ordinal": source.ordinal.to_string(),
                "depth": source.depth.to_string(),
            })),
            "recent_checked_layers": active.recent_checked_layers.iter().map(|layer| json!({
                "depth": layer.depth.to_string(),
                "states": layer.states.to_string(),
            })).collect::<Vec<_>>(),
        })),
    })
}

pub(crate) fn evidence<T>(requested: bool, written: &Result<Option<T>, Diagnostic>) -> Value {
    match written {
        Ok(Some(_)) => json!({"status": "saved"}),
        Ok(None) if requested => json!({"status": "unavailable"}),
        Ok(None) => json!({"status": "not_requested"}),
        Err(error) => json!({"status": "failed", "diagnostic": diagnostic(error)}),
    }
}

pub(crate) fn diagnostic(error: &Diagnostic) -> Value {
    json!({
        "kind": match error.kind {
            DiagnosticKind::Input => "input",
            DiagnosticKind::Unsupported => "unsupported",
            DiagnosticKind::Evaluation => "evaluation",
            DiagnosticKind::Cutoff => "cutoff",
            DiagnosticKind::NoInstance => "no_instance",
            DiagnosticKind::NoInitialState => "no_initial_state",
            DiagnosticKind::InvalidReplay => "invalid_replay",
        },
        "message": error.message,
        "span": error.span.as_ref().map(|span| json!({
            "start": span.start.to_string(),
            "end": span.end.to_string(),
        })),
    })
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

pub(crate) fn trigger_coverage(coverage: &model_workbench::TriggerCoverage) -> Value {
    use model_workbench::TriggerCoverage;
    match coverage {
        TriggerCoverage::NotApplicable => json!({"status": "not_applicable"}),
        TriggerCoverage::NotStarted => json!({"status": "not_started"}),
        TriggerCoverage::Observed {
            admissible_instances,
            initialized_instances,
            scans,
        } => json!({
            "status": "observed",
            "exhaustive": scans.exhaustive,
            "admissible_instances": admissible_instances.to_string(),
            "initialized_instances": initialized_instances.to_string(),
            "responses": scans.responses.iter().map(|response| json!({
                "no_trigger": response.no_trigger.to_string(),
                "immediate": response.immediate.to_string(),
                "pending": response.pending.to_string(),
                "pending_seeds": response.pending_seeds.to_string(),
            })).collect::<Vec<_>>(),
        }),
    }
}
