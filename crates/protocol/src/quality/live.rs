//! One labeled invariant traversal in a browser Worker.
use super::v3::ActionActivity;
use crate::WorkUnits;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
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
pub enum Kind {
    #[serde(rename = "invariant_coverage_v1")]
    InvariantCoverage,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Holds,
    Violation,
    Cutoff,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Branches {
    Unsupported { reason: String },
    Observed { exhaustive: bool, sites: Vec<Site> },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub start: usize,
    pub end: usize,
    pub kind: Construct,
    pub entered: Vec<bool>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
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
        if self.work.0 > self.work_limit.0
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
