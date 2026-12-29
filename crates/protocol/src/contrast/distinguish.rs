//! First-failure search v1. A verified schedule and the independent
//! alternative check answer different questions.
use super::v1::{self, Assessment, Disposition, PathStatus, PropertyEvidence, ReplayState};
use crate::{
    Witness, WorkUnits,
    check::v2::{DiagnosticReport, Engine},
    strict_json::Strict,
};
use serde::{Deserialize, Serialize, de};
use std::borrow::Cow;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/distinguishing-schedule/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report<'a> {
    pub schema: Schema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub property: Cow<'a, str>,
    pub baseline: Cow<'a, str>,
    pub alternative: Cow<'a, str>,
    pub work_limit: WorkUnits,
    pub pair_limit: WorkUnits,
    pub value_limit: WorkUnits,
    pub progress: Option<Progress>,
    pub result: Finding<'a>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub pairs: WorkUnits,
    pub retained_values: WorkUnits,
    pub edges: WorkUnits,
    pub shared_failures: WorkUnits,
    pub search_work: WorkUnits,
    pub verification_charge: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Initialization,
    Expansion,
    Retention,
    Evidence,
    Verification,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Finding<'a> {
    Exhausted {},
    Cutoff {
        phase: Phase,
    },
    Error {
        diagnostic: DiagnosticReport<'a>,
    },
    Distinguished {
        witness: Cow<'a, Witness>,
        /// The paired search supplies the baseline trace to ordinary contrast.
        verification: Box<v1::Report<'a>>,
    },
}

impl Report<'static> {
    /// Check accounting and identity before interpreting the report.
    /// Only original-model replay can verify the actual execution.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        if let Some(nested) = value["result"].get("verification") {
            v1::Report::decode(&serde_json::to_vec(nested)?)?;
        }
        let report = Self::deserialize(&value)?;
        if serde_json::to_value(&report)? != value || !report.coherent() {
            return Err(de::Error::custom(
                "inconsistent distinguishing schedule evidence",
            ));
        }
        Ok(report)
    }

    fn coherent(&self) -> bool {
        let Some(p) = &self.progress else {
            return matches!(self.result, Finding::Error { .. });
        };
        if !self
            .source_sha256
            .as_ref()
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            || p.pairs.0 > self.pair_limit.0
            || p.retained_values.0 > self.value_limit.0
            || p.shared_failures.0 > p.edges.0
            || p.edges.0 > p.search_work.0
            || (p.pairs.0 > 0 && p.search_work.0 == 0)
            || (p.pairs.0 == 0 && (p.edges.0 > 0 || p.retained_values.0 > 0))
            || p.pairs.0.saturating_sub(1) > p.edges.0 - p.shared_failures.0
            || p.search_work.0 > self.work_limit.0
            || p.verification_charge.0 > self.work_limit.0 - p.search_work.0
        {
            return false;
        }
        match &self.result {
            Finding::Error { .. } => false,
            Finding::Exhausted {} => p.pairs.0 > 0 && p.verification_charge.0 == 0,
            Finding::Cutoff { phase } => {
                matches!(phase, Phase::Verification) || p.verification_charge.0 == 0
            }
            Finding::Distinguished {
                witness,
                verification: v,
            } => {
                let n = witness.steps.len();
                if n == 0
                    || n as u64 > p.pairs.0
                    || n as u64 > p.edges.0 - p.shared_failures.0
                    || v.source_sha256 != self.source_sha256
                    || v.request.property != self.property
                    || v.request.baseline != self.baseline
                    || v.request.alternative != self.alternative
                    || v.engine.version != self.engine.version
                    || v.engine.revision != self.engine.revision
                    || v.request.mode != v1::Mode::Behavior
                    || v.request.baseline_origin != v1::Origin::Supplied
                    || v.request.work_limit.0 != self.work_limit.0 - p.search_work.0
                    || (if v.work_is_lower_bound {
                        v.request.work_limit
                    } else {
                        v.work
                    }) != p.verification_charge
                    || !matches!(v.baseline.as_ref().map(|b|&b.replay.state),Some(ReplayState::Verified{calls,lasso:None,..}) if *calls==n)
                {
                    return false;
                }
                if let Some(result) = v.alternative.as_ref().and_then(|side| side.result.as_ref())
                    && (result["selection"]["scenario"].as_str() != Some(self.alternative.as_ref())
                        || result["selection"]["property"].as_str() != Some(self.property.as_ref())
                        || result["has_witness"].as_bool()
                            != Some(result["verdict"] == "violation"))
                {
                    return false;
                }
                let Some(Assessment::Detailed(a)) = &v.assessment else {
                    return false;
                };
                let PropertyEvidence::Invariant(i) = &a.property else {
                    return false;
                };
                if i.first_false_state.is_some() || i.final_alternative_truth != Some(true) {
                    return false;
                }
                match (a.disposition, a.path.status, &a.path.blocked_step) {
                    (Some(Disposition::Blocked), PathStatus::Blocked, Some(b)) => {
                        i.final_baseline_truth == Some(true)
                            && i.first_truth_difference.is_none()
                            && b.call > 0
                            && b.call <= n
                            && b.call - 1 == a.path.completed_steps
                            && witness.steps[b.call - 1].action == b.action
                            && witness.steps[b.call - 1].arguments == b.arguments
                    }
                    (Some(Disposition::NoViolationOnPath), PathStatus::Completed, None) => {
                        a.path.completed_steps == n
                            && i.final_baseline_truth == Some(false)
                            && i.first_truth_difference
                                .as_ref()
                                .is_some_and(|d| d.state == n && !d.baseline && d.alternative)
                    }
                    _ => false,
                }
            }
        }
    }
}
