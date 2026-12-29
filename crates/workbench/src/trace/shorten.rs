//! Remove repeated copies of a verified temporal loop.
use super::{Payload, TEMPORAL_VERSION, encode, temporal::TemporalPayload};
use crate::{Diagnostic, DiagnosticKind, Document, ReplayOptions, ReplayReport};

use model_workbench_core::Meter;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopShorteningPhase {
    OriginalReplay,
    RepetitionScan,
    RetainedReplay,
}

#[derive(Debug)]
pub enum LoopShorteningOutcome {
    /// The original replay passed. No exact loop repetition was found.
    Unchanged { original_steps: usize },
    /// A shorter independently replayed trace. Prefix and lasso metadata are unchanged.
    Shortened {
        original_steps: usize,
        trace: Vec<u8>,
        replay: Box<ReplayReport>,
    },
    /// A required stage ran out of work. No replacement trace is available.
    Cutoff(LoopShorteningPhase),
}

#[derive(Debug)]
pub struct LoopShortening {
    pub outcome: LoopShorteningOutcome,
    /// Includes evaluator replay work and one unit per compared pair of steps.
    /// A failed replay with no exact count reserves its remaining allowance.
    pub work: u64,
}

/// Retain only the first copy of an exactly repeated grounded loop.
///
/// Strictly validates the original witness before looking for repetition.
/// Strictly replays any shortened witness against the same model and
/// obligation. The work allowance covers both replays and the equality scan.
/// Source decoding and bounded trace encoding do not consume logical work.
pub fn shorten_temporal_loop(
    document: &Document,
    original: &[u8],
    options: &ReplayOptions,
) -> Result<LoopShortening, Diagnostic> {
    use LoopShorteningOutcome::{Cutoff, Shortened, Unchanged};
    use LoopShorteningPhase::{OriginalReplay, RepetitionScan, RetainedReplay};
    let limit = options.work_limit.unwrap_or(crate::DEFAULT_WORK_LIMIT);
    let replay = |bytes, work_limit| {
        crate::replay_with_options(
            document,
            bytes,
            &ReplayOptions {
                work_limit: Some(work_limit),
                storage: options.storage,
            },
        )
    };
    let finished = |outcome, work| Ok(LoopShortening { outcome, work });
    let mut verified = match replay(original, limit) {
        Ok(report) => report,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            return finished(Cutoff(OriginalReplay), limit);
        }
        Err(error) => return Err(error),
    };
    let Some(lasso) = &verified.lasso else {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "loop shortening requires a temporal trace",
        ));
    };
    let original_steps = verified.witness.steps.len();
    let start = lasso.loop_start as usize;
    let meter = Meter::new(Some(limit - verified.work));
    let Some(period) = repeated_period(&verified.witness.steps[start..], &meter) else {
        return finished(Cutoff(RepetitionScan), verified.work + meter.work());
    };
    let charged = verified.work + meter.work();
    if period == original_steps - start {
        return finished(Unchanged { original_steps }, charged);
    }
    // Keep the owned prefix in place. Re-encoding only needs borrowed
    // state and a trace near the size limit need not clone the prefix.
    verified.witness.steps.truncate(start + period);
    let trace = encode(
        TEMPORAL_VERSION,
        TemporalPayload {
            base: Payload {
                source_sha256: document.source_sha256(),
                model: &verified.selection.model,
                scenario: &verified.selection.scenario,
                property: &verified.selection.property,
                bindings: &verified.instance.bindings,
                witness: &verified.witness,
            },
            lasso,
        },
    )?;
    let checked = match replay(&trace, limit - charged) {
        Ok(report) => report,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            return finished(Cutoff(RetainedReplay), limit);
        }
        Err(error) => return Err(error),
    };
    if checked.selection != verified.selection
        || checked.instance != verified.instance
        || checked.lasso.as_ref() != Some(lasso)
        || checked.witness != verified.witness
    {
        return Err(Diagnostic::new(
            DiagnosticKind::InvalidReplay,
            "shortened replay disagrees with the retained loop",
        ));
    }
    let work = charged + checked.work;
    finished(
        Shortened {
            original_steps,
            trace,
            replay: Box::new(checked),
        },
        work,
    )
}

/// The last longest proper suffix that equals a prefix yields the shortest
/// period, provided it divides the full length. Equality includes grounded
/// arguments and concrete destinations. The original loop has verified closure.
fn repeated_period<T: Eq>(steps: &[T], meter: &Meter) -> Option<usize> {
    let mut borders = vec![0; steps.len()];
    for index in 1..steps.len() {
        let mut border = borders[index - 1];
        loop {
            meter.charge().ok()?;
            if steps[index] == steps[border] {
                border += 1;
                break;
            }
            if border == 0 {
                break;
            }
            border = borders[border - 1];
        }
        borders[index] = border;
    }
    let width = steps.len() - borders.last().copied().unwrap_or(0);
    Some(if width > 0 && steps.len().is_multiple_of(width) {
        width
    } else {
        steps.len()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn repeated_period_agrees_with_exhaustive_periods(steps in proptest::collection::vec(0..5u8,1..80)) {
            let want=(1..=steps.len()).find(|&p|steps.len().is_multiple_of(p) && steps.iter().enumerate().all(|(i,s)|*s==steps[i%p])).unwrap();
            let meter=Meter::new(None);
            prop_assert_eq!(repeated_period(&steps,&meter),Some(want));
            let exact=meter.work();
            prop_assert_eq!(repeated_period(&steps,&Meter::new(Some(exact))),Some(want));
            if exact>0 {
                prop_assert_eq!(repeated_period(&steps,&Meter::new(Some(exact-1))),None);
            }
        }
    }
}
