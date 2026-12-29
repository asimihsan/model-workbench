use std::{io::Write, path::Path};

use model_workbench::{
    Diagnostic, Document, LoopShorteningOutcome, LoopShorteningPhase, ReplayOptions,
    shorten_temporal_loop,
};

use crate::{files, output_error};

pub(crate) fn run(
    out: &mut impl Write,
    document: &Document,
    original: &[u8],
    options: &ReplayOptions,
    destination: &Path,
) -> Result<u8, Diagnostic> {
    let report = shorten_temporal_loop(document, original, options)?;
    let work = report.work;
    match report.outcome {
        LoopShorteningOutcome::Unchanged { original_steps } => {
            writeln!(
                out,
                "status=unchanged original_steps={original_steps} work={work}"
            )
            .map_err(output_error)?;
            Ok(0)
        }
        LoopShorteningOutcome::Shortened {
            original_steps,
            trace,
            replay,
        } => {
            files::publish(destination, &trace)?;
            writeln!(
                out,
                "status=shortened original_steps={original_steps} retained_steps={} work={work}",
                replay.witness.steps.len()
            )
            .map_err(output_error)?;
            Ok(0)
        }
        LoopShorteningOutcome::Cutoff(phase) => {
            let phase = match phase {
                LoopShorteningPhase::OriginalReplay => "original-replay",
                LoopShorteningPhase::RepetitionScan => "repetition-scan",
                LoopShorteningPhase::RetainedReplay => "retained-replay",
            };
            writeln!(out, "status=cutoff phase={phase} work={work}").map_err(output_error)?;
            Ok(3)
        }
    }
}
