//! The same two strict replays and comparison budget as native replay.
use super::{Session, bad};
use crate::{
    Diagnostic, LoopShorteningOutcome as ResultKind, LoopShorteningPhase, ReplayOptions, WorkUnits,
};
use model_workbench_protocol::shortening::{Outcome, Phase, Report, Version};
use sha2::{Digest, Sha256};

pub(super) fn execute(
    session: &mut Session,
    source: &str,
    trace: &str,
    work_limit: WorkUnits,
) -> Result<serde_json::Value, Diagnostic> {
    let options = ReplayOptions {
        storage: session.storage,
        work_limit: Some(work_limit.0),
    };
    let document = session.document(source)?;
    let result = crate::shorten_temporal_loop(document, trace.as_bytes(), &options)?;
    let outcome = match result.outcome {
        ResultKind::Unchanged { original_steps } => Outcome::Unchanged { original_steps },
        ResultKind::Shortened {
            original_steps,
            trace,
            replay,
        } => Outcome::Shortened {
            original_steps,
            retained_steps: replay.witness.steps.len(),
            loop_start: replay
                .lasso
                .ok_or_else(|| bad("Missing retained loop"))?
                .loop_start,
            trace: String::from_utf8(trace).map_err(|_| bad("Invalid retained trace encoding"))?,
        },
        ResultKind::Cutoff(phase) => Outcome::Cutoff {
            phase: match phase {
                LoopShorteningPhase::OriginalReplay => Phase::OriginalReplay,
                LoopShorteningPhase::RepetitionScan => Phase::RepetitionScan,
                LoopShorteningPhase::RetainedReplay => Phase::RetainedReplay,
            },
        },
    };
    Ok(serde_json::json!(Report {
        kind: Version::V1,
        source_sha256: document.source_sha256.clone(),
        trace_sha256: crate::lower_hex(&Sha256::digest(trace.as_bytes())),
        work_limit,
        work: WorkUnits(result.work),
        outcome,
    }))
}
