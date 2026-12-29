//! Binding and transition reuse choices for certified representative traversal.

use crate::search::{Bound, binding_prefix::PrefixPlan, transition_census::TransitionCensus};
use crate::{
    Diagnostic, EmptyGroupCacheLimits, Meter, TransitionCacheExecution, TransitionCacheKind,
};

pub(super) use crate::BindingStrategy as BindingPolicy;

#[derive(Clone, Copy, Default)]
pub(super) enum ReusePolicy {
    #[default]
    Disabled,
    Observe,
    EmptyGroups(EmptyGroupCacheLimits),
    Deltas,
}

impl ReusePolicy {
    pub(super) fn cache_kind(self) -> Option<TransitionCacheKind> {
        match self {
            Self::Disabled | Self::Observe => None,
            Self::EmptyGroups(_) => Some(TransitionCacheKind::EmptyGroups),
            Self::Deltas => Some(TransitionCacheKind::Deltas),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct ExecutionRequest {
    pub(super) bindings: BindingPolicy,
    pub(super) reuse: ReusePolicy,
}

/// A supported pairing. The per-action binding planner still checks each
/// action and can fall back when indexing is ineligible.
pub(super) struct SupportedExecution(ExecutionRequest);

impl ExecutionRequest {
    pub(super) fn supported(self) -> Option<SupportedExecution> {
        match (self.bindings, self.reuse) {
            (BindingPolicy::Enumerate, _)
            | (_, ReusePolicy::Disabled)
            | (BindingPolicy::Membership, ReusePolicy::EmptyGroups(_)) => {
                Some(SupportedExecution(self))
            }
            // The prefix visitor has no counters for partial delta replay.
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct ExecutionPlan<'model> {
    pub(super) bindings: Option<PrefixPlan<'model>>,
    pub(super) census: Option<TransitionCensus>,
    pub(super) cache_execution: Option<TransitionCacheExecution>,
}

impl SupportedExecution {
    /// Build for the checked and admitted model. Census analysis has its
    /// own cap. If reuse is unavailable, keep the requested binding strategy.
    pub(super) fn prepare<'model>(
        self,
        bound: &Bound<'model>,
        meter: &Meter,
    ) -> Result<ExecutionPlan<'model>, Diagnostic> {
        let template = bound.template;
        let census = match self.0.reuse {
            ReusePolicy::Disabled => None,
            ReusePolicy::Observe => TransitionCensus::build(template).ok(),
            ReusePolicy::EmptyGroups(limits) => match self.0.bindings {
                BindingPolicy::Enumerate => TransitionCensus::empty_cache(template, limits).ok(),
                _ => TransitionCensus::indexed_empty_cache(template, limits).ok(),
            },
            ReusePolicy::Deltas => TransitionCensus::delta_cache(template).ok(),
        };
        let bindings = match self.0.bindings {
            BindingPolicy::Enumerate => None,
            BindingPolicy::Prefix => Some(PrefixPlan::build(template, meter)?),
            BindingPolicy::Membership => Some(PrefixPlan::build_for(template, meter, true)?),
        };
        let cache_execution = self
            .0
            .reuse
            .cache_kind()
            .map(|kind| TransitionCacheExecution::prepared(kind, census.as_ref()));
        Ok(ExecutionPlan {
            bindings,
            census,
            cache_execution,
        })
    }
}
