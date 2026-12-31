//! Versioned results of an explicitly requested reduced behavioral check.

use std::{borrow::Cow, collections::BTreeSet};

use serde::{Deserialize, Serialize};

use crate::check::v2::{
    ArtifactPublication, DiagnosticReport, Engine, Expectation, Judgement, validate_diagnostic,
};
use crate::{WorkUnits, configuration::valid_digest};

mod cache;
pub mod portable;
pub use cache::{EmptyCacheExecution, EmptyCacheLimits};
pub(crate) use cache::{consistent_cache, valid_cache_request};

pub const REPORT_BYTE_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/reduced-safety-check/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report<'a> {
    pub schema: Schema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub request: Request<'a>,
    pub check: Check<'a>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding_execution: Option<BindingExecution>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_cache_execution: Option<EmptyCacheExecution>,
    pub trace: Option<ArtifactPublication<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Request<'a> {
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub work_limit: WorkUnits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis_work_limit: Option<WorkUnits>,
    pub classes: Vec<AtomClass<'a>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding_strategy: Option<BindingStrategy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_cache_limits: Option<EmptyCacheLimits>,
    pub trace_requested: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AtomClass<'a> {
    pub sort: Cow<'a, str>,
    pub members: Vec<Cow<'a, str>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check<'a> {
    Checked { result: ResultEvidence },
    Error { diagnostic: DiagnosticReport<'a> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ResultEvidence {
    pub verdict: Verdict,
    pub expectation: Option<Expectation>,
    pub judgement: Option<Judgement>,
    pub representatives: WorkUnits,
    pub generated_named_edges: WorkUnits,
    pub work: Work,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Verdict {
    Holds,
    Violation { replayed_steps: WorkUnits },
    Cutoff { reason: Cutoff },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Cutoff {
    Planning,
    DependencyAnalysis,
    Traversal,
    Retention,
    Replay,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Work {
    pub used: WorkUnits,
    pub analysis: WorkUnits,
    pub replay: WorkUnits,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BindingStrategy {
    Prefix,
    Membership,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BindingExecution {
    pub planned_actions: BindingCounts,
    pub started_groups: BindingCounts,
    pub candidates: WorkUnits,
    pub prefix_rejections: WorkUnits,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BindingCounts {
    pub enumerate: WorkUnits,
    pub prefix: WorkUnits,
    pub membership: WorkUnits,
}

impl Report<'static> {
    /// Decode bounded evidence and check internal consistency.
    /// Replay remains necessary to establish the validity of a saved trace.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > REPORT_BYTE_LIMIT {
            return Err(serde::de::Error::custom(
                "reduced safety report exceeds its byte limit",
            ));
        }
        let crate::strict_json::Strict(value) = serde_json::from_slice(bytes)?;
        let report = Self::deserialize(&value)?;
        // Internally tagged unit variants can ignore surplus fields. Match
        // the value to the emitted shape before checking its relationships.
        if serde_json::to_value(&report)? != value || !report.is_consistent() {
            return Err(serde::de::Error::custom(
                "inconsistent reduced safety report",
            ));
        }
        Ok(report)
    }

    fn is_consistent(&self) -> bool {
        if self.request.trace_requested != self.trace.is_some()
            || self
                .source_sha256
                .as_deref()
                .is_some_and(|source| !valid_digest(source))
        {
            return false;
        }
        (self.source_sha256.is_some() || matches!(self.check, Check::Error { .. }))
            && valid_cache_request(
                self.request.empty_cache_limits,
                self.request.binding_strategy,
                &self.request.classes,
            )
            && consistent_cache(
                &self.check,
                self.request.empty_cache_limits,
                self.empty_cache_execution,
                self.binding_execution.as_ref(),
            )
            && consistent_bindings(
                &self.check,
                self.request.binding_strategy,
                &self.request.classes,
                self.binding_execution.as_ref(),
            )
            && consistent_analysis_limit(
                &self.check,
                self.request.work_limit,
                self.request.analysis_work_limit,
                self.request.classes.is_empty(),
            )
            && consistent_check(
                &self.check,
                self.trace.as_ref(),
                self.request.work_limit,
                valid_classes(&self.request.classes),
            )
    }
}

pub(crate) fn consistent_bindings(
    check: &Check<'_>,
    strategy: Option<BindingStrategy>,
    classes: &[AtomClass<'_>],
    execution: Option<&BindingExecution>,
) -> bool {
    let Some(strategy) = strategy else {
        return execution.is_none();
    };
    if classes.is_empty() {
        return false;
    }
    let result = match check {
        Check::Checked { result } => result,
        Check::Error { .. } => return execution.is_none(),
    };
    let planning_cutoff = matches!(
        result.verdict,
        Verdict::Cutoff {
            reason: Cutoff::Planning | Cutoff::DependencyAnalysis,
        }
    );
    let Some(execution) = execution else {
        return planning_cutoff;
    };
    let planned = &execution.planned_actions;
    let started = &execution.started_groups;
    !planning_cutoff
        && execution.prefix_rejections.0 <= execution.candidates.0
        && execution.candidates.0 <= result.work.used.0
        && (strategy == BindingStrategy::Membership || planned.membership.0 == 0)
        && [
            (started.enumerate, planned.enumerate),
            (started.prefix, planned.prefix),
            (started.membership, planned.membership),
        ]
        .into_iter()
        .all(|(groups, actions)| groups.0 <= result.representatives.0.saturating_mul(actions.0))
}

pub(crate) fn consistent_analysis_limit(
    check: &Check<'_>,
    work: WorkUnits,
    analysis: Option<WorkUnits>,
    projection_only: bool,
) -> bool {
    let (Some(cap), Check::Checked { result }) = (analysis, check) else {
        return true;
    };
    // Symmetry analysis includes additional planning phases.
    if projection_only && result.work.analysis.0 > cap.0 {
        return false;
    }
    match result.verdict {
        Verdict::Cutoff {
            reason: Cutoff::DependencyAnalysis,
        } => result.work.used.0 > cap.0 && result.work.used.0 < work.0,
        Verdict::Cutoff {
            reason: Cutoff::Planning,
        } => true,
        _ => cap.0 != 0,
    }
}

// Check the request shape once per report. Only the engine can establish
// enum membership and certify that swaps preserve this model and query.
pub(crate) fn valid_classes(classes: &[AtomClass<'_>]) -> bool {
    let mut sorts = BTreeSet::new();
    let mut generators = 0;
    for class in classes {
        let mut members = BTreeSet::new();
        if class.sort.is_empty()
            || !sorts.insert(class.sort.as_ref())
            || !(2..=17).contains(&class.members.len())
            || class
                .members
                .iter()
                .any(|member| member.is_empty() || !members.insert(member.as_ref()))
        {
            return false;
        }
        generators += class.members.len() - 1;
        if generators > 16 {
            return false;
        }
    }
    true
}

pub(crate) fn consistent_check(
    check: &Check<'_>,
    trace: Option<&ArtifactPublication<'_>>,
    work_limit: WorkUnits,
    classes_valid: bool,
) -> bool {
    let result = match check {
        Check::Checked { result } => result,
        Check::Error { diagnostic } => {
            return validate_diagnostic(diagnostic).is_ok()
                && matches!(trace, None | Some(ArtifactPublication::Unavailable));
        }
    };
    // Planning can exhaust its allowance before it reads the last class.
    if !classes_valid
        && !matches!(
            result.verdict,
            Verdict::Cutoff {
                reason: Cutoff::Planning
            }
        )
    {
        return false;
    }
    let violation = matches!(result.verdict, Verdict::Violation { .. });
    let trace_valid = match trace {
        Some(ArtifactPublication::Saved { sha256 }) => violation && valid_digest(sha256),
        Some(ArtifactPublication::Failed { diagnostic }) => {
            violation && validate_diagnostic(diagnostic).is_ok()
        }
        Some(ArtifactPublication::Unavailable) => !violation,
        None => true,
    };
    let judgement = match (result.expectation, result.verdict) {
        (None, _) => None,
        (Some(Expectation::Holds | Expectation::Violation), Verdict::Cutoff { .. }) => {
            Some(Judgement::Unresolved)
        }
        (Some(Expectation::Holds), Verdict::Holds)
        | (Some(Expectation::Violation), Verdict::Violation { .. }) => Some(Judgement::Met),
        (Some(Expectation::Holds), Verdict::Violation { .. })
        | (Some(Expectation::Violation), Verdict::Holds) => Some(Judgement::Unmet),
        _ => return false,
    };
    let replay_valid = match result.verdict {
        Verdict::Holds => result.representatives.0 > 0 && result.work.replay.0 == 0,
        Verdict::Violation { replayed_steps } => {
            replayed_steps.0 < result.representatives.0
                && replayed_steps.0 <= result.generated_named_edges.0
                && replayed_steps.0 < result.work.replay.0
        }
        Verdict::Cutoff {
            reason: Cutoff::Replay,
        } => result.representatives.0 > 0,
        Verdict::Cutoff { .. } => result.work.replay.0 == 0,
    };
    let reached = result.representatives.0 > 0;
    let traversal_valid = if reached {
        !matches!(
            result.verdict,
            Verdict::Cutoff {
                reason: Cutoff::Planning | Cutoff::DependencyAnalysis,
            },
        )
    } else {
        result.generated_named_edges.0 == 0
    };

    trace_valid
        && traversal_valid
        && replay_valid
        && result.judgement == judgement
        && result.work.used.0 <= work_limit.0
        && result
            .work
            .analysis
            .0
            .checked_add(result.work.replay.0)
            .is_some_and(|subtotal| {
                if reached {
                    // A representative cannot be retained by analysis or replay.
                    subtotal < result.work.used.0
                } else {
                    subtotal <= result.work.used.0
                }
            })
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Report<'static>>()
}
