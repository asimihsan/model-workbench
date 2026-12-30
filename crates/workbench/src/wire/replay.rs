//! Both views require the original model and a complete successful replay.
use super::{Session, limit, selection};
use crate::{
    Diagnostic, DiagnosticKind, MermaidOptions, ReplayOptions, WitnessDiagramInput, WitnessEnding,
};
use model_workbench_protocol::{WorkUnits, diagram::Diagram};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

pub(super) enum View {
    Steps,
    Diagram,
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
        View::Diagram => {
            let steps = report.witness.steps.len();
            if steps > 128 {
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
                &MermaidOptions::default(),
            );
            if diagram.text.len() > 48 * 1024 {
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
