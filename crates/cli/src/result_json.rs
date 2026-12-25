use std::io::Write;

use model_workbench::{
    CheckOptions, CheckReport, CutoffProgress, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind,
    Instance, InvariantProgress, Judgement,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{output_error, render};

pub(crate) struct Check<'a> {
    scenario: &'a str,
    property: &'a str,
    options: &'a CheckOptions,
    progress_requested: bool,
    instance_requested: bool,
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
            "engine": {
                "version": env!("CARGO_PKG_VERSION"),
                "revision": option_env!("MODEL_WORKBENCH_REVISION"),
            },
            "source_sha256": self.source_sha256,
            "request": {
                "scenario": self.scenario,
                "property": self.property,
                "instance": self.requested_instance,
                "instance_requested": self.instance_requested,
                "progress_requested": self.progress_requested,
                "options": {
                    "work_limit": self.options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT).to_string(),
                    "generation": self.options.generation,
                    "symmetry": self.options.symmetry,
                    "execution": self.options.execution,
                },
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

fn report_json(report: &CheckReport, progress: Option<&CutoffProgress>) -> Value {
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
        "judgement": report.judgement().map(|item| match item {
            Judgement::Met => "met",
            Judgement::Unmet => "unmet",
            Judgement::Unresolved => "unresolved",
        }),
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

fn diagnostic(error: &Diagnostic) -> Value {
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
