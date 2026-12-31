//! Bounded in-memory checking and witness replay for Workbench source.

mod action_order;
mod batch_plan;
mod bindings;
mod comparison;
mod configuration;
mod contrast;
pub use contrast::{
    TemporalDistinguishingOptions, TemporalDistinguishingReport, TemporalScheduleFinding,
    find_distinguishing_lasso,
};
mod description;
mod elaborate;
mod expectation;
mod fairness_assumptions;
mod fairness_budget;
mod fairness_minimality;
mod fairness_relaxation;
mod fairness_walk;
mod mermaid;
mod options;
mod quality;
mod queries;
mod refinement;
mod report;
mod response_operations;
mod rule_sensitivity;
#[doc(hidden)]
pub mod satisfiability;
#[cfg(feature = "model-session-study")]
mod session;
mod solver_check;
mod source_bundle;
mod source_diagnostic;
mod strict_json;
mod trace;

use std::{fmt, ops::Range, sync::Arc};

use model_workbench_core as core;
use model_workbench_syntax as syntax;
use sha2::{Digest, Sha256};

pub use action_order::{
    ActionOrderEvidence, ActionOrderReport, ActionOrderSpec, ActionOrderVerdict, GroundedAction,
    check_action_order, replay_action_order,
};
#[cfg(feature = "shared-safety-study")]
pub use batch_plan::SharingStats;
pub use batch_plan::{
    BatchCheckOptions, BatchCheckPlan, BatchQuerySelection, SequentialBatch, select_batch_queries,
};
pub use comparison::{
    FAIRNESS_PROBE_LIMIT, FairnessComparison, FairnessProbe, GraphReuseStats, compare_fairness,
    compare_fairness_reusing_graph,
};
pub use contrast::{
    BehaviorAssessment, BehaviorBlockedCall, BehaviorContrastBatch, BehaviorContrastRow,
    BehaviorDifference, BehaviorLoop, BehaviorObservable, BehaviorObservations, BehaviorPath,
    BehaviorTruthDifference, BehaviorValueDifference, ContrastAssessment, ContrastFairnessChanges,
    ContrastMode, ContrastOptions, ContrastOrigin, ContrastReport, ContrastRuleEvidence,
    ContrastRuleOrigin, ContrastSide, ContrastStage, ContrastStatus, ContrastWork,
    DistinguishingOptions, DistinguishingReport, MAX_CONTRAST_ALTERNATIVES, ScheduleFinding,
    SchedulePhase, VerifiedContrastTrace, assess_behavior_contrast, assess_behavior_contrast_batch,
    assess_fairness_contrast, assess_fairness_contrast_with_options, find_distinguishing_schedule,
};
pub use core::{
    CheckedLayer, ExpansionProgress, InitializationFallback, InvariantInstanceProgress,
    InvariantProgress,
};
pub use core::{LassoAssessment, OrderFailureSteps};
pub use core::{
    MaximumResponseCost, PendingActionCoverage, ResponseCoverage, ResponseOperationCost,
    TemporalCoverage, TemporalCutoffPhase, observe,
};
pub use description::{ModelDescription, QueryDescription, QueryKind, describe, describe_query};
pub use expectation::{Expectation, Judgement};
pub use fairness_assumptions::{
    FairnessAssumptions, FairnessObligation, FairnessSourceGroup, inspect_fairness_assumptions,
};
pub use fairness_budget::{FairnessBudget, FairnessTrace};
pub use fairness_minimality::{
    FAIRNESS_AXIS_LIMIT, FairnessMinimality, FairnessMinimalityReport, FairnessSetting,
    compare_fairness_minimality, compare_fairness_minimality_reusing_graph,
};
pub use fairness_relaxation::{
    DerivedFairnessModel, FairnessRelaxation, derive_fairness_relaxation,
};
pub use fairness_walk::{
    RelaxationChange, RelaxationEvent, RelaxationReplay, RelaxationResult, RelaxationSummary,
    visit_fairness_relaxations,
};
#[cfg(feature = "behavioral-reduction-study")]
pub use model_workbench_core::{
    ActionGroupCounts, BindingExecution, BindingStrategy, BindingStrategyCounts,
    CoupledSafetyStudy, DeltaGroupCacheStats, EmptyGroupCacheLimits, EmptyGroupCacheStats,
    OrderedEquivariance, PrefixCutoff, PrefixTraversal, ProjectedDeltaCacheReport,
    ProjectedEmptyCacheReport, ProjectedTransitionReuseReport, ProjectionCutoff, ProjectionOutcome,
    ProjectionReport, TransitionCacheAvailability, TransitionCacheExecution, TransitionCacheKind,
    TransitionReuseCounts, TransitionReuseReport, Verdict as ProjectionVerdict,
};
pub use quality::entities::{
    EntityCoverageProjection, EntityProjectionComparison, EntityProjectionFinding,
    EntityProjectionKey, EntityProjectionReport,
};
pub use quality::pending::{
    PendingCoverageJudgement, PendingCoverageReason, judge_pending_coverage,
};
pub use quality::{
    ActionActivityFinding, ActionActivityReport, ActionActivityRow, QUALITY_EVENT_LIMIT,
    QualityEvent, QualityFinding, QualityProbe, QualityReport, QualityWitness, inspect_quality,
};
#[cfg(feature = "behavioral-reduction-study")]
pub use queries::behavioral_reduction::{
    ClassDiscovery, OrdinaryReason, ReducedCheckOptions, ReducedSafetyCheck, ReducedSearchPlan,
    ReductionDecision, ReductionDecline, SafetyDependencyAudit, SafetyGoal, SafetySelection,
    audit_fixed_payload_transposition, audit_fixed_safety_dependencies, check_reduced_safety,
    check_reduced_safety_with_analysis_limit, check_reduced_safety_with_options,
    inspect_reduced_safety, inspect_reduced_safety_with_analysis_limit, study_discovered_classes,
    study_fixed_certified_payload_safety, study_fixed_ordered_safety, study_fixed_payload_safety,
    study_fixed_projected_counterexample, study_fixed_projected_payload_bindings,
    study_fixed_projected_payload_classes, study_fixed_projected_payload_delta_cache,
    study_fixed_projected_payload_empty_cache,
    study_fixed_projected_payload_empty_cache_with_limits,
    study_fixed_projected_payload_indexed_empty_cache, study_fixed_projected_payload_reuse,
    study_fixed_projected_payload_safety, study_fixed_safety_prefix,
    study_fixed_safety_projected_prefix, study_fixed_safety_projection,
    study_fixed_safety_projection_delta_cache, study_fixed_safety_projection_empty_cache,
    study_fixed_transition_reuse, study_safety_selection,
};
#[cfg(all(
    feature = "behavioral-reduction-study",
    feature = "shared-safety-study"
))]
pub use queries::behavioral_reduction::{
    SharedReducedSafetyBatch, try_check_shared_reduced_safety,
    try_check_shared_reduced_safety_with_analysis_limit,
};
#[cfg(feature = "safety-orbit-study")]
pub use queries::check_safety_orbits;
#[cfg(all(
    feature = "shared-safety-study",
    feature = "behavioral-reduction-study"
))]
pub use queries::shared_safety::{FixedProjectedSafetyBatch, study_fixed_projected_safety_batch};
#[cfg(feature = "shared-safety-study")]
pub use queries::shared_safety::{FixedSafetyBatch, FixedSafetyCheck, study_fixed_safety};
#[cfg(feature = "branch-observation-study")]
pub use queries::{
    AtomTriggerExample, BranchKind, DiscoveredBranch, InvariantBranchCoverage,
    InvariantBranchReport, ObservedInvariantBranches, QualityCheck, check_with_branch_coverage,
    check_with_quality_coverage, check_with_quality_progress, observe_invariant_branch_attempt,
    observe_invariant_branches,
};
pub use queries::{
    CutoffProgress, ObservedCutoffCheck, ObservedProgressCheck, check_with_cutoff_progress,
    check_with_progress,
};
pub use queries::{
    ScenarioCheck, ScenarioSelection, check, check_instance, check_instance_with_options,
    check_scenario_selection, check_with_options, check_with_trigger_coverage, select_query_inputs,
};
pub use response_operations::{
    ResponseOperationOptions, ResponseOperationReport, analyze_response_operations,
};
mod enumeration;
pub use enumeration::{
    EnumerationReport, EnumerationStatus, INSTANCE_PAGE_LIMIT, enumerate_instances,
};
pub mod wire;
pub use configuration::{
    INSTANCE_BYTE_LIMIT, decode_instance, encode_instance, encode_solver_instance,
};
pub use mermaid::{
    ActionLane, ActionStyle, DIAGRAM_STYLE_BYTE_LIMIT, DiagramDetail, DiagramStyle,
    ENVIRONMENT_PARTICIPANT, MermaidDiagram, MermaidOptions, WitnessDiagramInput, WitnessEnding,
    behavior_mermaid, decode_diagram_style, witness_mermaid,
};
pub use options::{
    CanonicalRows, CheckOptions, Coverage, ExecutionInfo, ExecutionMode, GenerationEngine,
    GenerationMode, ReplayOptions, StorageMode,
};
pub use refinement::{
    RefinementAction, RefinementArgument, RefinementEvidence, RefinementEvidenceSide,
    RefinementFailures, RefinementField, RefinementMapping, RefinementObligation, RefinementReport,
    RefinementSelection, RefinementSide, RefinementTarget, check_refinement, replay_refinement,
};
pub use report::{
    Atom, Binding, CheckReport, CheckResultV2, CheckStatistics, Instance, Lasso, ObservedCheck,
    Outcome, ReplayReport, STUTTER_ACTION, Scope, SelectionInfo, State, Stats, Step,
    TriggerCoverage, Value, Witness, WorkUnits,
};
pub use rule_sensitivity::{
    ConditionalEffects, DerivedRuleSetting, EventParameterSweep, EventSubsetReport, EventSwitch,
    FaultActivation, MAX_SENSITIVITY_JOBS, RuleInteraction, RuleSensitivityCell,
    RuleSensitivityEvidence, RuleSensitivityExecution, RuleSensitivityOptions,
    RuleSensitivityProgress, RuleSensitivityReport, RuleSensitivityRow, RuleSettingIdentity,
    RuleSubsetReport, check_rule_sensitivity, compare_effect_suppressions, compare_event_parameter,
    compare_event_subsets, compare_rule_sensitivity, compare_rule_sensitivity_with_activations,
    compare_rule_sensitivity_with_jobs, compare_rule_subsets, compare_rule_subsets_with_jobs,
    conditional_effects, derive_rule_setting, recreate_rule_setting, replay_rule_setting,
    sweep_rule_parameter, sweep_rule_parameter_with_jobs, with_rule_sensitivity_progress,
};
/// Inspect typed reads in a declared property without executing its model.
pub fn inspect_property(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<model_workbench_protocol::property_observations::Report, Diagnostic> {
    elaborate::inspect(document, scenario, property, work_limit)
}

/// Inspect the typed transition reads that may feed a behavioral property.
pub fn inspect_property_influence(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: u64,
) -> Result<model_workbench_protocol::property_influence::Report, Diagnostic> {
    elaborate::inspect_influence(document, scenario, property, work_limit)
}

#[cfg(feature = "model-session-study")]
pub use session::*;

#[cfg(feature = "shared-safety-study")]
pub use solver_check::try_shared_verified_safety;
pub use solver_check::{
    ExhaustiveNoInstance, SolverCheckReport, SolverEngine, SolverEvidence, SolverMode,
    SolverSelection, SolverSelectionReason, SolverVerdict, check_pinned_with_solver,
    check_with_retained_proof, check_with_solver, check_with_verified_solver,
};
#[cfg(feature = "owned-structural-solver")]
pub use solver_check::{OwnedCheckReport, VerifiedOwnedReport};
pub use syntax::SOURCE_BYTE_LIMIT;
pub use trace::{
    CONTINUATION_CHOICE_LIMIT, ChoiceCompleteness, ContinuationOutcome, FairnessKind,
    GuardEvidence, LoopShortening, LoopShorteningOutcome, LoopShorteningPhase, ObservedReplay,
    ObservedReplayGuards, ObservedReplayTransitions, ReplayDisablingEdges, ReplayFairness,
    ReplayFairnessPosition, ReplayFairnessReason, ReplayFairnessRule, ReplayGuardEdge,
    ReplayGuardReport, TRACE_BYTE_LIMIT, TemporalBranchPoint, TemporalChoicesReport,
    TemporalContinuationReport, TemporalContinuationRequest, TemporalContinuationSession,
    continuation_choices, continue_temporal, encode_trace, shorten_temporal_loop,
};

pub use source_bundle::{
    BUNDLE_MANIFEST_BYTE_LIMIT, BundleManifest, BundleSource, BundledModel, bundle_model,
};

pub const DEFAULT_WORK_LIMIT: u64 = 5_000_000;

pub use model_workbench_protocol::check::v2::DiagnosticKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub message: String,
    pub span: Option<Range<usize>>,
}

impl Diagnostic {
    pub(crate) fn new(kind: DiagnosticKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            span: None,
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        if let Some(span) = &self.span {
            write!(f, " (bytes {}..{})", span.start, span.end)?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}

/// Parsed source and its byte identity. Reuse it for multiple independent queries.
/// Clones share the immutable syntax tree and its original source bytes.
#[derive(Clone, Debug)]
pub struct Document {
    tree: Arc<syntax::SyntaxTree>,
    source_sha256: String,
}

impl Document {
    /// Lowercase SHA-256 of the exact source bytes used to prepare this model.
    pub fn source_sha256(&self) -> &str {
        &self.source_sha256
    }
}

/// Parse bounded UTF-8 model source and record its exact byte identity.
pub fn prepare(source: &str) -> Result<Document, Diagnostic> {
    let _phase = observe::span(observe::Phase::Parse);
    if source.len() > SOURCE_BYTE_LIMIT {
        return Err(Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!("source exceeds {SOURCE_BYTE_LIMIT} bytes"),
        ));
    }
    let parsed = syntax::parse_bounded(source).map_err(|error| syntax_error(source, error))?;
    Ok(Document {
        tree: Arc::new(parsed.tree),
        source_sha256: lower_hex(&Sha256::digest(source.as_bytes())),
    })
}

/// Add one ordinary check for an undeclared scenario and property pair.
/// The returned source differs from the original only by that check, has
/// no expectation on the added query, and can be saved for ordinary replay.
pub fn prepare_ad_hoc(
    source: &str,
    scenario: &str,
    property: &str,
) -> Result<(String, Document), Diagnostic> {
    let baseline = prepare(source)?;
    let root = baseline.tree.root();
    let (scenario, property) = elaborate::ad_hoc_names(root, scenario, property)?;
    append_checks(source, &baseline, &[(scenario, property)])
}

/// Reuse an exact declared query or add an expectation-free check for a
/// supported undeclared property. The returned source is present only
/// when a check was synthesized.
pub fn prepare_declared_or_ad_hoc(
    source: &str,
    scenario: &str,
    property: &str,
) -> Result<(Option<String>, Document), Diagnostic> {
    let original = prepare(source)?;
    let checks = elaborate::ad_hoc_contrast_names(original.tree.root(), scenario, &[], property)?;
    if checks.is_empty() {
        return Ok((None, original));
    }
    let (derived, document) = append_checks(source, &original, &checks)?;
    Ok((Some(derived), document))
}

/// Add only the missing ordinary checks for a behavioral contrast.
/// Existing checks and expectations are preserved, and other queries are not selected.
pub fn prepare_ad_hoc_contrast(
    source: &str,
    baseline: &str,
    alternatives: &[&str],
    property: &str,
) -> Result<(String, Document), Diagnostic> {
    if alternatives.is_empty() || alternatives.len() > MAX_CONTRAST_ALTERNATIVES {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("contrast needs 1 to {MAX_CONTRAST_ALTERNATIVES} alternatives"),
        ));
    }
    let original = prepare(source)?;
    let checks =
        elaborate::ad_hoc_contrast_names(original.tree.root(), baseline, alternatives, property)?;
    if checks.is_empty() {
        return Ok((source.to_owned(), original));
    }
    append_checks(source, &original, &checks)
}

fn append_checks(
    source: &str,
    baseline: &Document,
    checks: &[(&str, &str)],
) -> Result<(String, Document), Diagnostic> {
    use std::fmt::Write as _;

    let derived = append_model_declarations(source, baseline, |output, newline| {
        for (scenario, property) in checks {
            write!(output, "  check {property} in {scenario}{newline}")
                .expect("infallible String write");
        }
    })?;
    let document = prepare(&derived)?;
    Ok((derived, document))
}

/// Lowercase hexadecimal for digest bytes; `sha2` 0.11 outputs no longer implement `LowerHex`.
pub(crate) fn lower_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

fn append_model_declarations(
    source: &str,
    baseline: &Document,
    append: impl FnOnce(&mut String, &str),
) -> Result<String, Diagnostic> {
    let root = baseline.tree.root();
    // The parser omits punctuation children but includes their lexemes
    // in the model span. Trailing trivia is outside that span.
    let offset = root
        .span()
        .and_then(|span| span.end.checked_sub(1))
        .filter(|offset| source.as_bytes().get(*offset) == Some(&b'}'))
        .ok_or_else(|| Diagnostic::new(DiagnosticKind::Input, "missing model closing brace"))?;
    let (prefix, suffix) = source.split_at(offset);
    let newline = if prefix
        .rsplit_once('\n')
        .is_some_and(|(line, _)| line.ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let mut derived = format!("{prefix}{newline}");
    append(&mut derived, newline);
    derived.push_str(suffix);
    Ok(derived)
}

fn syntax_error(source: &str, error: syntax::Diagnostic) -> Diagnostic {
    use syntax::Diagnostic as ParseError;
    let (kind, message, span) = match error {
        ParseError::Lexical { span } => (DiagnosticKind::Input, "invalid token".into(), Some(span)),
        ParseError::Syntax { span, expected } => {
            let mut message = source_diagnostic::at(source, span.start, "invalid syntax");
            if !expected.is_empty() {
                use std::fmt::Write as _;
                write!(message, "\nexpected {}", expected.join(", "))
                    .expect("infallible String write");
            }
            if let Some(hint) = syntax::contextual_syntax_hint(source, &span) {
                message.push('\n');
                message.push_str(match hint {
                    syntax::SyntaxHint::ExistentialQuantifier => "Use `any x in T: ...` for an existential quantifier.",
                    syntax::SyntaxHint::ReservedIdentifier => "This word is reserved. Choose a different identifier.",
                    syntax::SyntaxHint::ActionGuard => "Use `when true` for an always enabled update, or `where { ... }` for a relation.",
                });
            }
            (DiagnosticKind::Input, message, Some(span))
        }
        ParseError::BoundedSyntax { source } => {
            (DiagnosticKind::Input, "invalid syntax".into(), Some(source))
        }
        ParseError::Cutoff(resource) => (
            DiagnosticKind::Cutoff,
            format!("parser resource limit: {resource:?}"),
            None,
        ),
        ParseError::Ambiguous => (DiagnosticKind::Input, "ambiguous source".into(), None),
        other => (
            DiagnosticKind::Input,
            format!("parser error: {other:?}"),
            None,
        ),
    };
    Diagnostic {
        kind,
        message,
        span,
    }
}

/// Validate a recorded path against its source, actions, and selected endpoint.
pub fn replay(
    document: &Document,
    trace_bytes: &[u8],
    work_limit: Option<u64>,
) -> Result<ReplayReport, Diagnostic> {
    replay_with_options(
        document,
        trace_bytes,
        &ReplayOptions {
            work_limit,
            ..Default::default()
        },
    )
}

pub fn replay_with_options(
    document: &Document,
    trace_bytes: &[u8],
    options: &ReplayOptions,
) -> Result<ReplayReport, Diagnostic> {
    let _phase = observe::span(observe::Phase::Replay);
    trace::replay(
        document,
        trace_bytes,
        options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        options.storage,
    )
}

/// Validate an ordinary trace and explain its fairness when it is temporal.
/// Finite traces still validate normally and have no fairness explanation.
pub fn replay_with_fairness(
    document: &Document,
    trace_bytes: &[u8],
    options: &ReplayOptions,
) -> Result<ObservedReplay, Diagnostic> {
    let _phase = observe::span(observe::Phase::Replay);
    trace::replay_inner::<true>(
        document,
        trace_bytes,
        options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        options.storage,
    )
}

/// Validate a trace and report disabling transitions of its shown fairness rules.
pub fn replay_with_fairness_transitions(
    document: &Document,
    trace_bytes: &[u8],
    options: &ReplayOptions,
) -> Result<ObservedReplayTransitions, Diagnostic> {
    let _phase = observe::span(observe::Phase::Replay);
    let mut details = trace::ReplayDetails::default();
    let replay = trace::replay_with_transitions_inner::<true>(
        document,
        trace_bytes,
        options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        options.storage,
        Some(&mut details),
    )?;
    Ok(ObservedReplayTransitions {
        replay,
        disabling_edges: details.disabling_edges,
    })
}

/// Explain disabling guards with a distinct work allowance after replay succeeds.
pub fn replay_with_fairness_guards(
    document: &Document,
    trace_bytes: &[u8],
    options: &ReplayOptions,
    guard_work_limit: u64,
) -> Result<ObservedReplayGuards, Diagnostic> {
    let _phase = observe::span(observe::Phase::Replay);
    let mut details = trace::ReplayDetails {
        disabling_edges: Vec::new(),
        guards: Some((guard_work_limit, ReplayGuardReport::default())),
    };
    let replay = trace::replay_with_transitions_inner::<true>(
        document,
        trace_bytes,
        options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        options.storage,
        Some(&mut details),
    )?;
    Ok(ObservedReplayGuards {
        transitions: ObservedReplayTransitions {
            replay,
            disabling_edges: details.disabling_edges,
        },
        guards: details.guards.expect("requested guard diagnostics").1,
    })
}

fn evaluation_kind(error: core::Diagnostic) -> DiagnosticKind {
    match error {
        core::Diagnostic::Domain(core::DomainError::MaterializationLimit)
        | core::Diagnostic::StateLimit => DiagnosticKind::Cutoff,
        _ => DiagnosticKind::Evaluation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_out_of_state_numbers_is_reported_as_incomplete() {
        assert_eq!(
            evaluation_kind(core::Diagnostic::StateLimit),
            DiagnosticKind::Cutoff
        );
    }
}
