//! Exact finite checking for typed model instances.
mod budget;
mod domain;
mod expression;
pub mod observe;
mod search;
mod storage;
mod value;

pub use budget::Meter;
pub use domain::{DomainError, MAX_VALUE_NODES, Sort, Value};
pub use expression::{Diagnostic, Expr, Read, dependencies::ReadSlots};
pub use search::{
    Action, ActionActivity, ActionInfluence, AssessedFairnessRule, AtomTriggerAbsence,
    CheckedModel, CheckedStaticTemplate, CheckedTemplate, ConditionalEffectGroup, Edge,
    ExecutionInfo, ExecutionMode, Fairness, FairnessKind, GenerationMode, GraphReuseStats,
    GroundedFairnessRule, InitializationFallback, InstanceReport, InstanceStats, Lasso,
    LassoAssessment, LassoStart, MaximumResponseCost, Model, PROPERTY_INFLUENCE_WORK_LIMIT,
    PendingActionCount, PendingActionCoverage, PropertyInfluence, Query, ReplayDisablingEdges,
    ReplayError, ReplayFailure, ReplayFairness, ReplayFairnessPosition, ReplayFairnessRule,
    ReplayGuard, Report, Response, ResponseCoverage, ResponseOperationCost, State, StaticReport,
    StaticTemplate, StaticVerdict, StaticVisit, Stats, Step, Successors, Template, TemporalChoices,
    TemporalContinuation, TemporalCoverage, TemporalCutoffPhase, TemporalGraphSession,
    TemporalQualityReport, TemporalQuery, TemporalReport, TemporalStep, TemporalVerdict, Verdict,
    Witness,
};
#[cfg(feature = "behavioral-reduction-study")]
pub use search::{
    ActionGroupCounts, BindingExecution, BindingStrategy, BindingStrategyCounts, BooleanSafety,
    BooleanSafetyAdmission, CoupledSafetyStudy, DeltaGroupCacheStats, EmptyGroupCacheLimits,
    EmptyGroupCacheStats, FixedSafetyAudit, OrderedAtomPartition, OrderedAtomSwap,
    OrderedEquivariance, OrderedOrbitKey, OrderedOrbitPlan, PrefixCounts, PrefixCutoff,
    PrefixSuccessors, PrefixTraversal, ProjectedDeltaCacheReport, ProjectedEmptyCacheReport,
    ProjectedTransitionReuseReport, ProjectionCutoff, ProjectionOutcome, ProjectionReport,
    ReductionDecline, ReductionPlan, ReductionPlanOutcome, SafetyReadAudit,
    TransitionCacheAvailability, TransitionCacheExecution, TransitionCacheKind,
    TransitionReuseCounts, TransitionReuseReport,
};
pub use search::{ActionOrder, GroundedUpdate, OrderFailureSteps};
pub use search::{BoundedLassoError, BoundedLassoLimits, MAX_BOUNDED_LASSO_STEPS};
pub use search::{CheckedLayer, ExpansionProgress, InvariantInstanceProgress, InvariantProgress};
pub use search::{
    GroundedStepError, ObservationScanError, PinnedExecution, PinnedInvariant, PinnedResponse,
    ScheduleFailure, ScheduleOutcome, ScheduleReport, StateChoice,
};
pub use search::{
    LassoSchedule, TemporalCall, TemporalScheduleObservations, TemporalScheduleReport,
};
pub use search::{
    RefinementAction, RefinementArgument, RefinementError, RefinementFailures, RefinementMapping,
    RefinementModel, RefinementObligation, RefinementReport, check_refinement,
    replay_refinement_prefix,
};
#[cfg(feature = "shared-safety-study")]
pub use search::{SharedInstanceRequest, SharedSafetyBatch, SharedSafetyResult, SharedTraversal};
#[cfg(all(
    feature = "shared-safety-study",
    feature = "behavioral-reduction-study"
))]
pub use search::{SharedProjectedSafetyBatch, SharedProjectedTraversal};
pub use value::{MapRef, MapValue, SetRef, SetValue, ValueKind, ValueRef};

/// Physical collection storage policy, independent of search algorithms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StorageMode {
    #[default]
    Auto,
    Generic,
}

/// Keep unqualified temporal storage on its reference implementation.
pub(crate) fn temporal_storage_mode(mode: StorageMode, enabled: bool) -> StorageMode {
    if enabled { mode } else { StorageMode::Generic }
}
