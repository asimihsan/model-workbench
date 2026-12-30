//! Retention limits and activation evidence for indexed empty-group reuse.

use serde::{Deserialize, Serialize};

use crate::WorkUnits;

use super::{AtomClass, BindingCounts, BindingExecution, BindingStrategy, Check, Cutoff, Verdict};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EmptyCacheLimits {
    pub keys: u32,
    pub ordinals: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum EmptyCacheExecution {
    NotPlanned,
    AnalysisLimit,
    Ready {
        eligible_actions: WorkUnits,
        retention_limited_groups: WorkUnits,
        hits: WorkUnits,
        charged_work: WorkUnits,
        retained_keys: WorkUnits,
        retained_ordinals: WorkUnits,
    },
}

pub(crate) fn valid_cache_request(
    limits: Option<EmptyCacheLimits>,
    strategy: Option<BindingStrategy>,
    classes: &[AtomClass<'_>],
) -> bool {
    limits.is_none_or(|limits| {
        limits.keys <= 16_384
            && limits.ordinals <= 1_048_576
            && strategy == Some(BindingStrategy::Membership)
            && !classes.is_empty()
    })
}

pub(crate) fn consistent_cache(
    check: &Check<'_>,
    limits: Option<EmptyCacheLimits>,
    execution: Option<EmptyCacheExecution>,
    bindings: Option<&BindingExecution>,
) -> bool {
    let (Some(limits), Check::Checked { result }) = (limits, check) else {
        return execution.is_none();
    };
    let stopped_before_cache = matches!(
        result.verdict,
        Verdict::Cutoff {
            reason: Cutoff::Planning | Cutoff::DependencyAnalysis,
        }
    );
    match execution {
        Some(EmptyCacheExecution::NotPlanned) => stopped_before_cache,
        Some(EmptyCacheExecution::AnalysisLimit) => !stopped_before_cache,
        Some(EmptyCacheExecution::Ready {
            eligible_actions,
            retention_limited_groups,
            hits,
            charged_work,
            retained_keys,
            retained_ordinals,
        }) => {
            let Some(bindings) = bindings else {
                return false;
            };
            let planned = total(bindings.planned_actions);
            !stopped_before_cache
                && u128::from(eligible_actions.0) <= planned
                && u128::from(hits.0) + total(bindings.started_groups)
                    <= u128::from(result.representatives.0).saturating_mul(planned)
                && retained_keys.0 <= u64::from(limits.keys)
                && retained_ordinals.0 <= u64::from(limits.ordinals)
                && charged_work.0
                    <= result
                        .work
                        .used
                        .0
                        .saturating_sub(result.work.analysis.0)
                        .saturating_sub(result.work.replay.0)
                && u128::from(hits.0) + u128::from(retention_limited_groups.0)
                    <= u128::from(result.representatives.0) * u128::from(eligible_actions.0)
                && (hits.0 == 0 || retained_keys.0 != 0)
                && (charged_work.0 == 0 || hits.0 != 0)
                && (limits.keys != 0 || retention_limited_groups.0 == 0)
                && (retained_ordinals.0 == 0 || retained_keys.0 != 0)
                && (eligible_actions.0 != 0
                    || (retained_keys.0 == 0 && retention_limited_groups.0 == 0))
        }
        None => false,
    }
}

fn total(counts: BindingCounts) -> u128 {
    u128::from(counts.enumerate.0) + u128::from(counts.prefix.0) + u128::from(counts.membership.0)
}
