//! Bounded temporal contrast. The nested report records independent verification.
use std::borrow::Cow;

use serde::{Deserialize, Serialize, de};

use super::{
    distinguish::Phase,
    v1::{self, Assessment, Disposition, PropertyEvidence, ReplayState},
};
use crate::{
    Lasso, SelectionInfo, Value, Witness, WorkUnits,
    check::v2::{DiagnosticReport, Engine},
    strict_json::Strict,
};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/distinguishing-lasso/v1")]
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
    pub prefix_limit: WorkUnits,
    pub loop_limit: WorkUnits,
    pub value_limit: WorkUnits,
    pub progress: Option<Progress>,
    pub result: Finding<'a>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub shared_lassos: WorkUnits,
    pub open_alternatives: WorkUnits,
    pub search_work: WorkUnits,
    pub verification_charge: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Finding<'a> {
    BoundsReached {},
    Cutoff {
        phase: Phase,
    },
    Error {
        diagnostic: DiagnosticReport<'a>,
    },
    Distinguished {
        witness: Cow<'a, Witness>,
        verification: Box<v1::Report<'a>>,
    },
}

// This wire version describes the native search's maximum total depth.
const MAX_STEPS: u64 = 64;

impl Report<'_> {
    /// Bind this report's displayed witness to a separately replayed trace.
    /// The caller supplies the digest of the exact trace bytes it checked.
    pub fn matches_replayed_baseline(
        &self,
        source_sha256: &str,
        selection: &SelectionInfo,
        trace_sha256: &str,
        witness: &Witness,
        lasso: &Lasso,
    ) -> bool {
        let Finding::Distinguished {
            witness: reported,
            verification,
        } = &self.result
        else {
            return false;
        };
        self.source_sha256.as_deref() == Some(source_sha256)
            && self.baseline == selection.scenario
            && self.property == selection.property
            && reported.as_ref() == witness
            && matches!(
                verification.baseline.as_ref().map(|side| &side.replay.state),
                Some(ReplayState::Verified { sha256: reported_sha, lasso: Some(reported_lasso), .. })
                    if reported_sha == trace_sha256 && reported_lasso.as_ref() == lasso
            )
    }
}

impl Report<'static> {
    /// Decode the report and check alignment with the nested contrast evidence.
    /// Verifying execution and fairness requires ordinary replay against the model.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        if let Some(verification) = value["result"].get("verification") {
            v1::Report::decode(&serde_json::to_vec(verification)?)?;
        }
        let report = Self::deserialize(&value)?;
        if serde_json::to_value(&report)? != value || !report.coherent() {
            return Err(de::Error::custom(
                "inconsistent distinguishing lasso evidence",
            ));
        }
        Ok(report)
    }

    fn coherent(&self) -> bool {
        let Some(progress) = &self.progress else {
            return matches!(self.result, Finding::Error { .. });
        };
        if !self.source_sha256.as_deref().is_some_and(|digest| {
            digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        }) || progress.search_work.0 > self.work_limit.0
            || progress.verification_charge.0 > self.work_limit.0 - progress.search_work.0
            || progress
                .shared_lassos
                .0
                .saturating_add(progress.open_alternatives.0)
                > progress.search_work.0
            || self.loop_limit.0 == 0
            || self.prefix_limit.0.saturating_add(self.loop_limit.0) > MAX_STEPS
        {
            return false;
        }
        match &self.result {
            Finding::Error { .. } => false,
            Finding::BoundsReached {} => progress.verification_charge.0 == 0,
            Finding::Cutoff { phase } => {
                matches!(phase, Phase::Verification) || progress.verification_charge.0 == 0
            }
            Finding::Distinguished {
                witness,
                verification,
            } => self.matches_verification(witness, verification, progress),
        }
    }

    fn matches_verification(&self, witness: &Witness, v: &v1::Report<'_>, p: &Progress) -> bool {
        if v.source_sha256 != self.source_sha256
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
        {
            return false;
        }
        if let Some(result) = v.alternative.as_ref().and_then(|side| side.result.as_ref())
            && (result["selection"]["scenario"].as_str() != Some(self.alternative.as_ref())
                || result["selection"]["property"].as_str() != Some(self.property.as_ref())
                || result["has_witness"].as_bool() != Some(result["verdict"] == "violation"))
        {
            return false;
        }
        let Some(ReplayState::Verified {
            calls,
            lasso: Some(lasso),
            ..
        }) = v.baseline.as_ref().map(|side| &side.replay.state)
        else {
            return false;
        };
        let start = lasso.loop_start as usize;
        if *calls != witness.steps.len()
            || start >= *calls
            || start as u64 > self.prefix_limit.0
            || (*calls - start) as u64 > self.loop_limit.0
            || !lasso.grounding.is_empty()
            || lasso.trigger > lasso.loop_start
        {
            return false;
        }
        let retained = witness
            .initial
            .iter()
            .chain(
                witness
                    .steps
                    .iter()
                    .flat_map(|step| step.arguments.iter().chain(&step.destination)),
            )
            .map(|binding| nodes(&binding.value))
            .fold(0, u64::saturating_add);
        if retained > self.value_limit.0 {
            return false;
        }
        let entry = if start == 0 {
            &witness.initial
        } else {
            &witness.steps[start - 1].destination
        };
        if entry != &witness.steps[*calls - 1].destination {
            return false;
        }
        let Some(Assessment::Detailed(assessment)) = &v.assessment else {
            return false;
        };
        let (PropertyEvidence::Temporal(property), Some(loop_)) =
            (&assessment.property, &assessment.loop_evidence)
        else {
            return false;
        };
        if property.grounding.as_ref() != lasso.grounding
            || property.trigger != lasso.trigger as usize
            || loop_.trigger != property.trigger
            || loop_.start != start
            || loop_.positions != *calls - start
        {
            return false;
        }
        match assessment.disposition {
            Some(Disposition::Blocked) => {
                assessment
                    .path
                    .blocked_step
                    .as_ref()
                    .is_some_and(|blocked| {
                        blocked
                            .call
                            .checked_sub(1)
                            .and_then(|i| witness.steps.get(i))
                            .is_some_and(|step| {
                                step.action == blocked.action && step.arguments == blocked.arguments
                            })
                    })
            }
            Some(
                Disposition::InitialRejected
                | Disposition::TriggerAbsent
                | Disposition::ResponseSeen
                | Disposition::ExcludedByFairness,
            ) => true,
            _ => false,
        }
    }
}

fn nodes(value: &Value) -> u64 {
    match value {
        Value::Bool(_) | Value::Atom(_) | Value::Nat(_) => 1,
        Value::Record(fields) | Value::Set(fields) | Value::Seq(fields) => {
            fields.iter().map(nodes).fold(1, u64::saturating_add)
        }
        Value::Map(entries) => entries
            .iter()
            .flat_map(|(key, value)| [nodes(key), nodes(value)])
            .fold(1, u64::saturating_add),
    }
}
