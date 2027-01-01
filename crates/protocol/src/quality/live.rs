//! One labeled coverage traversal in a browser Worker.
use super::v3::ActionActivity;
use crate::WorkUnits;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub kind: Kind,
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub work_limit: WorkUnits,
    pub work: WorkUnits,
    pub states: WorkUnits,
    pub verdict: Verdict,
    pub branches: Branches,
    pub actions: ActionActivity,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Kind {
    #[serde(rename = "invariant_coverage_v1")]
    InvariantCoverage,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Holds,
    Violation,
    Cutoff,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Branches {
    Unsupported { reason: String },
    Observed { exhaustive: bool, sites: Vec<Site> },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub start: usize,
    pub end: usize,
    pub kind: Construct,
    pub entered: Vec<bool>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Construct {
    Conditional,
    Implication,
    Match,
}

impl Report {
    /// Check structural consistency. The engine establishes reachability.
    pub fn consistent(&self, source: &str) -> bool {
        let complete = self.verdict == Verdict::Holds && self.states.0 > 0;
        let mut remaining = self.work.0;
        if self.work.0 > self.work_limit.0
            || (self.states.0 > 0 && self.work.0 == 0)
            || !self.actions.rows().iter().all(|row| {
                let Some(rest) = remaining.checked_sub(row.named.0) else {
                    return false;
                };
                remaining = rest;
                true
            })
            || (self.actions.exhaustive() && !complete)
            || (self.verdict == Verdict::Violation && self.states.0 == 0)
            || (self.verdict != Verdict::Cutoff
                && self.states.0 > 0
                && self.actions.initialized_instances().0 == 0)
        {
            return false;
        }
        match &self.branches {
            Branches::Unsupported { reason } => !reason.is_empty(),
            Branches::Observed { exhaustive, sites } => {
                (!exhaustive || complete)
                    && sites
                        .windows(2)
                        .all(|pair| (pair[0].start, pair[0].end) < (pair[1].start, pair[1].end))
                    && sites.iter().all(|site| {
                        site.start < site.end
                            && source.get(site.start..site.end).is_some()
                            && match site.kind {
                                Construct::Conditional | Construct::Implication => {
                                    site.entered.len() == 2
                                }
                                Construct::Match => (1..=64).contains(&site.entered.len()),
                            }
                    })
            }
        }
    }
}

/// One response clause. Counts are summed over the selected scenario.
/// Pending edges count once per outstanding grounding, so they can exceed
/// the number of distinct named edges.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PendingReport {
    pub kind: PendingKind,
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    pub work_limit: WorkUnits,
    pub work: WorkUnits,
    pub states: WorkUnits,
    pub verdict: Verdict,
    pub exhaustive: bool,
    pub rows: Vec<PendingRow>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum PendingKind {
    #[serde(rename = "pending_coverage_v1")]
    PendingCoverage,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PendingRow {
    pub action: String,
    pub named: WorkUnits,
    pub pending: WorkUnits,
    pub discharging: WorkUnits,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PendingFinding {
    Observed,
    OutsideOnly,
    Disabled,
    Unknown,
}

impl PendingReport {
    pub fn consistent(&self) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        let mut remaining = self.work.0;
        let mut graph_work = self.work.0;
        self.work.0 <= self.work_limit.0
            && (self.states.0 == 0 || self.work.0 > 0)
            && (!self.exhaustive || self.verdict == Verdict::Holds)
            && (self.verdict == Verdict::Cutoff || self.states.0 > 0)
            && self.rows.len() <= 4096
            && self.rows.iter().all(|row| {
                let Some(rest) = remaining.checked_sub(row.pending.0) else {
                    return false;
                };
                remaining = rest;
                let Some(rest) = graph_work.checked_sub(row.named.0) else {
                    return false;
                };
                graph_work = rest;
                !row.action.is_empty()
                    && seen.insert(&row.action)
                    && row.discharging.0 <= row.pending.0
                    && (row.named.0 == 0 || (self.states.0 > 0 && self.work.0 > 0))
                    && (row.pending.0 == 0 || row.named.0 > 0)
            })
    }

    /// Only an exhaustive scan can establish absence.
    pub fn findings(&self) -> impl Iterator<Item = (&PendingRow, PendingFinding)> {
        self.rows.iter().map(|row| {
            let finding = if row.pending.0 > 0 {
                PendingFinding::Observed
            } else if !self.exhaustive || self.verdict != Verdict::Holds {
                PendingFinding::Unknown
            } else if row.named.0 > 0 {
                PendingFinding::OutsideOnly
            } else {
                PendingFinding::Disabled
            };
            (row, finding)
        })
    }
}
