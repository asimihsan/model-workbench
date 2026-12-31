//! Exact repetition removal from a temporal witness. The digest fields name
//! the input bytes. Only strict replay can verify a replacement against them.
use crate::WorkUnits;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub kind: Version,
    pub source_sha256: String,
    pub trace_sha256: String,
    pub work_limit: WorkUnits,
    pub work: WorkUnits,
    pub outcome: Outcome,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Version {
    #[serde(rename = "loop_shortening_v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    Unchanged {
        original_steps: usize,
    },
    Shortened {
        original_steps: usize,
        retained_steps: usize,
        loop_start: u32,
        trace: String,
    },
    Cutoff {
        phase: Phase,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    OriginalReplay,
    RepetitionScan,
    RetainedReplay,
}

impl Report {
    /// Check shape and accounting against a request. The caller must compute
    /// the digests independently and replay the returned artifact for trust.
    pub fn read(
        raw: &serde_json::Value,
        source_sha256: &str,
        trace_sha256: &str,
        original: &str,
        limit: u64,
    ) -> Option<Self> {
        let report = Self::deserialize(raw).ok()?;
        if !digest(source_sha256)
            || !digest(trace_sha256)
            || report.source_sha256 != source_sha256
            || report.trace_sha256 != trace_sha256
            || report.work_limit.0 != limit
            || report.work.0 > limit
            || serde_json::to_value(&report).ok()? != *raw
        {
            return None;
        }
        let paid = report.work.0;
        let replay_cost = |n: usize| u64::try_from(n).ok()?.checked_mul(2)?.checked_add(3);
        if let Outcome::Cutoff { phase } = &report.outcome {
            if paid != limit {
                return None;
            }
            if matches!(phase, Phase::OriginalReplay) {
                return Some(report);
            }
        }
        let input = temporal(original, source_sha256)?;
        let n = input.witness.steps.len();
        let start = input.lasso.loop_start as usize;
        let width = n - start;
        let mut scan_cost = replay_cost(n)?;
        let period = repeated_period(&input.witness.steps[start..], || {
            scan_cost = scan_cost.checked_add(1)?;
            Some(())
        })?;
        match &report.outcome {
            Outcome::Cutoff {
                phase: Phase::RepetitionScan,
            } if width > 1 && paid >= replay_cost(n)? => {}
            Outcome::Cutoff {
                phase: Phase::RetainedReplay,
            } if period < width && paid >= scan_cost => {}
            Outcome::Unchanged { original_steps }
                if period == width && *original_steps == n && paid >= scan_cost => {}
            Outcome::Shortened {
                original_steps,
                retained_steps,
                loop_start,
                trace,
            } => {
                if *original_steps != n
                    || input.lasso.loop_start != *loop_start
                    || start >= *retained_steps
                    || *retained_steps >= n
                    || *retained_steps != start + period
                    || paid < scan_cost.checked_add(replay_cost(*retained_steps)?)?
                {
                    return None;
                }
                let kept = temporal(trace, source_sha256)?;
                if kept.model != input.model
                    || kept.scenario != input.scenario
                    || kept.property != input.property
                    || kept.bindings != input.bindings
                    || kept.lasso != input.lasso
                    || kept.witness.initial != input.witness.initial
                    || kept.witness.steps != input.witness.steps[..*retained_steps]
                {
                    return None;
                }
            }
            _ => return None,
        }
        Some(report)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Temporal {
    source_sha256: String,
    model: String,
    scenario: String,
    property: String,
    bindings: Vec<crate::Binding>,
    witness: crate::Witness,
    lasso: crate::Lasso,
}

fn temporal(trace: &str, source: &str) -> Option<Temporal> {
    if trace.len() > 16 * 1024 * 1024 {
        return None;
    }
    let crate::strict_json::Strict(raw) = serde_json::from_str(trace).ok()?;
    let payload = Temporal::deserialize(&raw["payload"]).ok()?;
    let steps = &payload.witness.steps;
    let start = payload.lasso.loop_start as usize;
    if raw.as_object()?.len() != 3
        || raw["version"] != 2
        || !digest(raw["sha256"].as_str()?)
        || payload.source_sha256 != source
        || payload.lasso.trigger > payload.lasso.loop_start
        || start >= steps.len()
        || serde_json::to_value(&payload).ok()? != raw["payload"]
    {
        return None;
    }
    let entry = if start == 0 {
        &payload.witness.initial
    } else {
        &steps[start - 1].destination
    };
    (entry == &steps.last()?.destination).then_some(payload)
}

fn digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The last longest proper suffix that equals a prefix yields the shortest
/// period, provided it divides the full length. Equality includes grounded
/// arguments and concrete destinations. The original loop has verified closure.
/// Charge once before each comparison. An empty sequence has no period.
pub fn repeated_period<T: Eq>(
    steps: &[T],
    mut charge: impl FnMut() -> Option<()>,
) -> Option<usize> {
    if steps.is_empty() {
        return None;
    }
    let mut borders = vec![0; steps.len()];
    for index in 1..steps.len() {
        let mut border = borders[index - 1];
        loop {
            charge()?;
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
