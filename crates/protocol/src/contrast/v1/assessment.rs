//! Evidence from evaluating the baseline execution under the alternative.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize};

use super::{StageStatus, Strength};
use crate::{Binding, Value};

mod observations;
mod validate;
pub(crate) use validate::coherent;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    InitialRejected,
    Blocked,
    LoopOpen,
    TriggerAbsent,
    ResponseSeen,
    ExcludedByFairness,
    Survives,
    NoViolationOnPath,
    NoBaselineViolation,
}

impl Disposition {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InitialRejected => "initial_rejected",
            Self::Blocked => "blocked",
            Self::LoopOpen => "loop_open",
            Self::TriggerAbsent => "trigger_absent",
            Self::ResponseSeen => "response_seen",
            Self::ExcludedByFairness => "excluded_by_fairness",
            Self::Survives => "survives",
            Self::NoViolationOnPath => "no_violation_on_path",
            Self::NoBaselineViolation => "no_baseline_violation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PathStatus {
    Unfinished,
    Completed,
    InitialRejected,
    Blocked,
}

impl PathStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unfinished => "unfinished",
            Self::Completed => "completed",
            Self::InitialRejected => "initial_rejected",
            Self::Blocked => "blocked",
        }
    }
}

pub struct TemporalDisposition {
    pub closed: Option<bool>,
    pub trigger_truth: Option<bool>,
    pub response_seen: bool,
    pub fairness_excludes: Option<bool>,
}

/// Interpret the outcomes of replaying a single schedule under an alternative.
pub fn behavior_disposition(
    path: PathStatus,
    invariant_failed: bool,
    temporal: Option<TemporalDisposition>,
) -> Option<Disposition> {
    match path {
        PathStatus::Unfinished => return None,
        PathStatus::InitialRejected => return Some(Disposition::InitialRejected),
        PathStatus::Blocked => {
            return Some(if invariant_failed {
                Disposition::Survives
            } else {
                Disposition::Blocked
            });
        }
        PathStatus::Completed => {}
    }
    if let Some(temporal) = temporal {
        if !temporal.closed? {
            return Some(Disposition::LoopOpen);
        }
        let excluded = temporal.fairness_excludes?;
        return Some(if !temporal.trigger_truth? {
            Disposition::TriggerAbsent
        } else if temporal.response_seen {
            Disposition::ResponseSeen
        } else if excluded {
            Disposition::ExcludedByFairness
        } else {
            Disposition::Survives
        });
    }
    Some(if invariant_failed {
        Disposition::Survives
    } else {
        Disposition::NoViolationOnPath
    })
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum Assessment<'a> {
    Detailed(Box<DetailedAssessment<'a>>),
    Summary(AssessmentSummary),
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AssessmentSummary {
    pub status: StageStatus,
    pub disposition: Option<Disposition>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DetailedAssessment<'a> {
    pub status: StageStatus,
    pub disposition: Option<Disposition>,
    pub path: PathEvidence<'a>,
    pub property: PropertyEvidence<'a>,
    #[serde(rename = "loop")]
    pub loop_evidence: Option<LoopEvidence<'a>>,
    pub fairness: Option<FairnessEvidence<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observations: Option<Observations<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct PathEvidence<'a> {
    pub status: PathStatus,
    pub completed_steps: usize,
    pub first_different_state: Option<usize>,
    // Fairness-only assessments omit this field. Behavior assessments use null
    // when there is no observed difference.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub first_difference: Option<Option<Cow<'a, BehaviorDifference>>>,
    pub blocked_step: Option<Cow<'a, BehaviorBlockedCall>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum PropertyEvidence<'a> {
    Temporal(TemporalEvidence<'a>),
    Invariant(InvariantEvidence<'a>),
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TemporalEvidence<'a> {
    pub grounding: Cow<'a, [Binding]>,
    pub trigger: usize,
    pub trigger_truth: Option<bool>,
    pub first_response: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct InvariantEvidence<'a> {
    pub first_false_state: Option<usize>,
    pub first_truth_difference: Option<Cow<'a, BehaviorTruthDifference>>,
    pub final_baseline_truth: Option<bool>,
    pub final_alternative_truth: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct LoopEvidence<'a> {
    pub trigger: usize,
    pub start: usize,
    pub positions: usize,
    pub closed: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub closure_difference: Option<Option<ClosureDifference<'a>>>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ClosureDifference<'a> {
    pub entry_state: usize,
    pub closing_state: usize,
    pub total_changed: usize,
    pub omitted: usize,
    pub omitted_names: Cow<'a, [String]>,
    pub changes: Vec<ClosureValueChange<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct ClosureValueChange<'a> {
    pub name: Cow<'a, str>,
    pub entry: Cow<'a, Value>,
    pub end: Cow<'a, Value>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct FairnessEvidence<'a> {
    pub raw_rules: usize,
    pub distinct_rules: usize,
    pub rejected_count: usize,
    pub sampled_rejected_count: usize,
    pub rejected: Vec<RejectedRule<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct RejectedRule<'a> {
    pub obligation: usize,
    pub action: Cow<'a, str>,
    pub kind: Strength,
    pub arguments: Cow<'a, [Binding]>,
    pub enabled_count: usize,
    pub occurrence_count: usize,
    pub first_enabled: Option<usize>,
    pub first_disabled: Option<usize>,
    pub first_occurrence: Option<usize>,
    pub omitted_positions: usize,
    pub enabled_at: Vec<usize>,
    pub disabled_at: Vec<usize>,
    pub origins: Vec<RuleOrigin>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct RuleOrigin {
    pub group: usize,
    pub occurrences: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Observations<'a> {
    pub scheduled_states: usize,
    pub compared_states: usize,
    pub variables: Cow<'a, [BehaviorObservable]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BehaviorObservable {
    pub name: String,
    pub differing_states: usize,
    pub first_different_state: Option<usize>,
    /// Null if the initial state could not be compared.
    pub last_state_differs: Option<bool>,
    /// A bounded sample of the first difference, when its values fit.
    pub first_difference: Option<BehaviorValueDifference>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BehaviorBlockedCall {
    pub call: usize,
    pub source_state: usize,
    pub action: String,
    pub arguments: Vec<Binding>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BehaviorDifference {
    pub state: usize,
    pub total_changed: usize,
    pub omitted: usize,
    pub changes: Vec<BehaviorValueDifference>,
    pub omitted_names: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BehaviorValueDifference {
    pub name: String,
    pub baseline: Value,
    pub alternative: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct BehaviorTruthDifference {
    pub state: usize,
    pub baseline: bool,
    pub alternative: bool,
}
