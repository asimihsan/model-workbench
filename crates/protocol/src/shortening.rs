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
        limit: u64,
    ) -> Option<Self> {
        let report = Self::deserialize(raw).ok()?;
        let digest = |text: &str| {
            text.len() == 64
                && text
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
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
        match &report.outcome {
            Outcome::Cutoff { .. } if report.work.0 == limit => {}
            Outcome::Unchanged { original_steps } if *original_steps > 0 && report.work.0 > 0 => {}
            Outcome::Shortened {
                original_steps,
                retained_steps,
                loop_start,
                trace,
            } => {
                let start = *loop_start as usize;
                if start >= *retained_steps
                    || retained_steps >= original_steps
                    || !(original_steps - start).is_multiple_of(retained_steps - start)
                    || trace.is_empty()
                    || report.work.0 == 0
                {
                    return None;
                }
            }
            _ => return None,
        }
        Some(report)
    }
}
