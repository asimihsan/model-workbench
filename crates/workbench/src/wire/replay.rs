//! Both views require the original model and a complete successful replay.
use super::{Session, limit, selection};
use crate::{
    Diagnostic, DiagnosticKind, MermaidOptions, ReplayOptions, WitnessDiagramInput, WitnessEnding,
};
use model_workbench_protocol::{WorkUnits, diagram::Diagram};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::fmt::{self, Write};

const MAX_BYTES: usize = 48 * 1024;

impl Session {
    /// Check that the returned execution matches the supplied artifact.
    /// Strict replay separately establishes its validity against the model.
    pub fn matches_replay_evidence(&mut self, source: &str, trace: &str, report: &str) -> bool {
        if trace.len() > crate::trace::TRACE_BYTE_LIMIT || report.len() > super::WIRE_BYTE_LIMIT {
            return false;
        }
        let Ok(crate::strict_json::Strict(report)) = serde_json::from_str(report) else {
            return false;
        };
        let storage = self.storage;
        report["trace_sha256"] == crate::lower_hex(&Sha256::digest(trace.as_bytes()))
            && self.document(source).is_ok_and(|document| {
                crate::trace::matches_replay_payload(document, trace.as_bytes(), &report, storage)
            })
    }
}

pub(super) enum View {
    Steps,
    Diagram(crate::DiagramDetail),
}

pub(super) fn execute(
    session: &mut Session,
    source: &str,
    trace: &str,
    work_limit: Option<String>,
    view: View,
) -> Result<Json, Diagnostic> {
    let storage = session.storage;
    let document = session.document(source)?;
    let report = crate::replay_with_options(
        document,
        trace.as_bytes(),
        &ReplayOptions {
            work_limit: limit(work_limit)?,
            storage,
        },
    )?;
    let trace_sha256 = crate::lower_hex(&Sha256::digest(trace.as_bytes()));
    match view {
        View::Steps => Ok(json!({
            "kind": "replay", "selection": selection(&report.selection), "instance": report.instance,
            "trace_sha256": trace_sha256, "witness": report.witness,
            "lasso": report.lasso, "work": report.work.to_string()
        })),
        View::Diagram(detail) => {
            let steps = report.witness.steps.len();
            if steps > 128 || display_floor(&report, detail).is_err() {
                return Err(too_large());
            }
            let diagram = crate::witness_mermaid(
                WitnessDiagramInput {
                    selection: &report.selection,
                    instance: Some(&report.instance),
                    ending: WitnessEnding::Replayed,
                    witness: &report.witness,
                    lasso: report.lasso.as_ref(),
                },
                &MermaidOptions {
                    detail,
                    ..Default::default()
                },
            );
            if diagram.text.len() > MAX_BYTES {
                return Err(too_large());
            }
            Ok(json!(Diagram::Replay {
                source_sha256: document.source_sha256.clone(),
                trace_sha256,
                selection: report.selection,
                steps,
                lasso: report.lasso,
                work: WorkUnits(report.work),
                mermaid: diagram.text,
            }))
        }
    }
}

fn too_large() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "The diagram exceeds 128 steps or 48 KiB. Use the trace viewer or export with replay --mermaid.",
    )
}

// Count only text the selected replay view always emits. Layout may collapse
// whitespace and add escapes, so the final UTF-8 length is still authoritative.
// Stream large maps and sequences into a counter before allocating labels.
struct Remaining(usize);

impl Write for Remaining {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for ch in text.chars().filter(|c| !c.is_whitespace()) {
            self.0 = self.0.checked_sub(ch.len_utf8()).ok_or(fmt::Error)?;
        }
        Ok(())
    }
}

fn display_floor(report: &crate::ReplayReport, detail: crate::DiagramDetail) -> fmt::Result {
    let mut remaining = Remaining(MAX_BYTES);
    let selection = &report.selection;
    write!(
        remaining,
        "{}{}{}",
        selection.model, selection.scenario, selection.property
    )?;
    let full = detail == crate::DiagramDetail::Full;
    if full {
        for binding in selection.bindings.iter().chain(&report.witness.initial) {
            write!(remaining, "{}{}", binding.name, binding.value)?;
        }
    }
    if report.instance.bindings != selection.bindings {
        for binding in report
            .instance
            .bindings
            .iter()
            .filter(|b| full || !selection.bindings.contains(b))
        {
            write!(remaining, "{}{}", binding.name, binding.value)?;
        }
    }
    if let Some(lasso) = &report.lasso {
        for binding in &lasso.grounding {
            write!(remaining, "{}{}", binding.name, binding.value)?;
        }
    }
    let mut previous = &report.witness.initial;
    for step in &report.witness.steps {
        if step.action != model_workbench_protocol::STUTTER_ACTION {
            remaining.write_str(&step.action)?;
            for binding in step.arguments.iter().chain(step.changes(previous)) {
                write!(remaining, "{}{}", binding.name, binding.value)?;
            }
        }
        previous = &step.destination;
    }
    Ok(())
}
