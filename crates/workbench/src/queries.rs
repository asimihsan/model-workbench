use model_workbench_core as core;
#[cfg(feature = "behavioral-reduction-study")]
pub(crate) mod behavioral_reduction;
#[cfg(feature = "branch-observation-study")]
mod branch_observation;
mod policy;
#[cfg(feature = "branch-observation-study")]
mod quality_observation;
#[cfg(feature = "shared-safety-study")]
mod shared_instances;
#[cfg(feature = "shared-safety-study")]
pub(crate) mod shared_safety;
#[cfg(feature = "branch-observation-study")]
pub use branch_observation::{
    BranchKind, DiscoveredBranch, InvariantBranchCoverage, InvariantBranchReport,
    ObservedInvariantBranches, check_with_branch_coverage, observe_invariant_branch_attempt,
    observe_invariant_branches,
};
pub(crate) use policy::{axis_limit, configure};
#[cfg(feature = "branch-observation-study")]
pub use quality_observation::{
    AtomTriggerExample, QualityCheck, check_with_quality_coverage, check_with_quality_progress,
};
#[cfg(feature = "shared-safety-study")]
pub(crate) use shared_instances::shared_declared_safety;
#[cfg(test)]
mod flexible_paxos_tests;

use crate::bindings::decode;
#[cfg(test)]
use crate::elaborate::elaborate;
use crate::elaborate::{SelectedQuery, Selection, elaborate_with_storage};
use crate::report;
use crate::{
    Binding, CheckReport, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Instance,
    ObservedCheck, Outcome, Stats, TriggerCoverage, evaluation_kind,
};

/// Run a declared query over the scenario's complete or generated instances.
pub fn check(
    document: &Document,
    scenario: &str,
    property: &str,
    work_limit: Option<u64>,
) -> Result<CheckReport, Diagnostic> {
    check_with_options(
        document,
        scenario,
        property,
        &crate::CheckOptions {
            work_limit,
            ..Default::default()
        },
    )
}

/// Check one complete assignment. The scope and fixed scenario bindings must agree.
pub fn check_instance(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: &Instance,
    work_limit: Option<u64>,
) -> Result<CheckReport, Diagnostic> {
    check_instance_with_options(
        document,
        scenario,
        property,
        instance,
        &crate::CheckOptions {
            work_limit,
            ..Default::default()
        },
    )
}

/// Check with explicit generation and representative-coverage policy.
pub fn check_with_options(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &crate::CheckOptions,
) -> Result<CheckReport, Diagnostic> {
    run(document, scenario, property, None, options)
}
/// Check a complete configuration with an explicit work budget.
pub fn check_instance_with_options(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: &Instance,
    options: &crate::CheckOptions,
) -> Result<CheckReport, Diagnostic> {
    run(document, scenario, property, Some(instance), options)
}

/// Scope and constant bindings selected before a scenario check.
#[derive(Debug)]
pub struct ScenarioSelection {
    pub selection: crate::SelectionInfo,
    /// Constants left free for ordinary instance selection.
    pub unbound_constants: Vec<String>,
}

/// A declared safety or liveness check with its selected inputs, if available.
#[derive(Debug)]
pub struct ScenarioCheck {
    pub inputs: Option<ScenarioSelection>,
    pub result: Result<CheckReport, Diagnostic>,
}

/// Resolve a declared query's scope and constant bindings without searching.
pub fn select_query_inputs(
    document: &Document,
    scenario: &str,
    property: &str,
) -> Result<ScenarioSelection, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, Default::default())?;
    Ok(selection_inputs(&selected, scenario, property))
}

fn selection_inputs(selected: &Selection, scenario: &str, property: &str) -> ScenarioSelection {
    ScenarioSelection {
        selection: report::selection(selected, scenario, property),
        unbound_constants: selected
            .constants
            .iter()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.clone())
            .collect(),
    }
}

/// Check a declared state invariant, action invariant, or temporal property independently.
///
/// The selected scope and constant bindings remain available when checking
/// those inputs returns a diagnostic. A witness instance is separate evidence.
pub fn check_scenario_selection(
    document: &Document,
    scenario: &str,
    property: &str,
    options: &crate::CheckOptions,
) -> ScenarioCheck {
    let mut inputs = None;
    let result = elaborate_with_storage(document.tree.root(), scenario, property, options.storage)
        .and_then(|selected| {
            if !matches!(
                &selected.plan,
                SelectedQuery::Structural {
                    universal: true,
                    ..
                } | SelectedQuery::Behavior {
                    query: core::Query::Invariant(_) | core::Query::TransitionInvariant(_),
                    ..
                } | SelectedQuery::Temporal { .. }
            ) {
                return Err(Diagnostic::new(
                    DiagnosticKind::Unsupported,
                    "scenario comparison requires a state invariant, action invariant, or temporal check",
                ));
            }
            let scenario_inputs = selection_inputs(&selected, scenario, property);
            let selection = scenario_inputs.selection.clone();
            inputs = Some(scenario_inputs);
            run_selected(
                document,
                selected,
                selection,
                None,
                options,
                &check_meter(options),
                None,
            )
        });
    ScenarioCheck { inputs, result }
}

/// Run a declared query with opt-in trigger coverage. Provide an instance
/// to pin the constants and scope using the ordinary instance-check rules.
/// The check result retains its normal reports and diagnostics.
pub fn check_with_trigger_coverage(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: Option<&Instance>,
    options: &crate::CheckOptions,
) -> ObservedCheck {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, options.storage);
    observe_selection(
        document, scenario, property, instance, options, selected, None,
    )
}

/// A check and, for a labeled invariant work cutoff, its completed exploration.
#[derive(Debug)]
pub struct ObservedProgressCheck {
    pub result: Result<CheckReport, Diagnostic>,
    pub progress: Option<core::InvariantProgress>,
}

/// Check with optional progress evidence. The ordinary result, witness and
/// charged work are preserved. Other query kinds have no invariant progress.
pub fn check_with_progress(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: Option<&Instance>,
    options: &crate::CheckOptions,
) -> ObservedProgressCheck {
    let observed = observe_cutoff(document, scenario, property, instance, options, false);
    let progress = match observed.progress {
        Some(CutoffProgress::Invariant(progress)) => Some(progress),
        _ => None,
    };
    ObservedProgressCheck {
        result: observed.result,
        progress,
    }
}

/// Progress from a labeled invariant or temporal check interrupted by its work limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CutoffProgress {
    Invariant(core::InvariantProgress),
    Temporal(core::TemporalCutoffPhase),
}

/// The ordinary check result and the available cutoff observation.
#[derive(Debug)]
pub struct ObservedCutoffCheck {
    pub result: Result<CheckReport, Diagnostic>,
    pub progress: Option<CutoffProgress>,
}

/// Check with opt-in cutoff evidence without changing the result or charged work.
/// A cutoff before temporal graph construction has no temporal phase.
pub fn check_with_cutoff_progress(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: Option<&Instance>,
    options: &crate::CheckOptions,
) -> ObservedCutoffCheck {
    observe_cutoff(document, scenario, property, instance, options, true)
}

fn observe_cutoff(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: Option<&Instance>,
    options: &crate::CheckOptions,
    include_temporal: bool,
) -> ObservedCutoffCheck {
    let mut progress = None;
    let result = elaborate_with_storage(document.tree.root(), scenario, property, options.storage)
        .and_then(|selected| {
            let selection = report::selection(&selected, scenario, property);
            run_selected(
                document,
                selected,
                selection,
                instance,
                options,
                &check_meter(options),
                Some(Observation::CutoffProgress {
                    progress: &mut progress,
                    include_temporal,
                }),
            )
        });
    ObservedCutoffCheck { result, progress }
}

pub(crate) fn observe_selection(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: Option<&Instance>,
    options: &crate::CheckOptions,
    selected: Result<Selection, Diagnostic>,
    graph_reuse: Option<&mut crate::comparison::GraphReuse>,
) -> ObservedCheck {
    let mut trigger_coverage = TriggerCoverage::NotStarted;
    let meter = check_meter(options);
    let result = selected.and_then(|selected| {
        let selection = report::selection(&selected, scenario, property);
        run_selected(
            document,
            selected,
            selection,
            instance,
            options,
            &meter,
            Some(Observation::Temporal(TemporalObservation {
                trigger_coverage: &mut trigger_coverage,
                graph_reuse,
                quality: None,
            })),
        )
    });
    ObservedCheck {
        result,
        trigger_coverage,
        work: meter.work(),
    }
}

/// Check a safety invariant using the experimental anonymous-participant quotient.
/// Representative and labeled executions report their own state and edge counts.
#[cfg(feature = "safety-orbit-study")]
pub fn check_safety_orbits(
    document: &Document,
    scenario: &str,
    property: &str,
    participant: &str,
    work_limit: Option<u64>,
) -> Result<CheckReport, Diagnostic> {
    let options = crate::CheckOptions {
        work_limit,
        ..Default::default()
    };
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, options.storage)?;
    if !matches!(
        &selected.plan,
        SelectedQuery::Behavior {
            query: core::Query::Invariant(_),
            ..
        }
    ) || !selected.atoms.get(participant).is_some_and(|names| {
        names
            .iter()
            .enumerate()
            .all(|(i, name)| name == &format!("@{participant}#{i}"))
    }) {
        return Err(unsupported_orbits());
    }
    let selection = report::selection(&selected, scenario, property);
    run_selected(
        document,
        selected,
        selection,
        None,
        &options,
        &check_meter(&options),
        Some(Observation::SafetyOrbits(participant)),
    )
}

#[cfg(feature = "safety-orbit-study")]
fn unsupported_orbits() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Unsupported,
        "participant symmetry requires a fixed safety check over a certified anonymous sort",
    )
}

pub(crate) fn check_meter(options: &crate::CheckOptions) -> core::Meter {
    core::Meter::new(Some(options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT)))
}

pub(crate) fn decode_constants(
    selected: &Selection,
    values: &[Binding],
    meter: &core::Meter,
) -> Result<Vec<core::Value>, Diagnostic> {
    let names = selected
        .constants
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    decode(&selected.atoms, &names, values, meter)
}

fn run(
    document: &Document,
    scenario: &str,
    property: &str,
    pinned: Option<&Instance>,
    options: &crate::CheckOptions,
) -> Result<CheckReport, Diagnostic> {
    let selected =
        elaborate_with_storage(document.tree.root(), scenario, property, options.storage)?;
    let selection = report::selection(&selected, scenario, property);
    run_declared(document, selected, selection, pinned, options)
}

pub(crate) fn run_declared(
    document: &Document,
    selected: Selection,
    selection: crate::SelectionInfo,
    pinned: Option<&Instance>,
    options: &crate::CheckOptions,
) -> Result<CheckReport, Diagnostic> {
    run_selected(
        document,
        selected,
        selection,
        pinned,
        options,
        &check_meter(options),
        None,
    )
}

enum Observation<'a> {
    #[cfg(feature = "branch-observation-study")]
    Quality {
        triggers: &'a mut TriggerCoverage,
        initialized: &'a mut u64,
        temporal: TemporalQualityObservation<'a>,
    },
    Temporal(TemporalObservation<'a>),
    CutoffProgress {
        progress: &'a mut Option<CutoffProgress>,
        include_temporal: bool,
    },
    #[cfg(feature = "safety-orbit-study")]
    SafetyOrbits(&'a str),
}

struct TemporalObservation<'a> {
    trigger_coverage: &'a mut TriggerCoverage,
    graph_reuse: Option<&'a mut crate::comparison::GraphReuse>,
    quality: Option<TemporalQualityObservation<'a>>,
}

struct TemporalQualityObservation<'a> {
    atom_trigger_absences: &'a mut Vec<core::AtomTriggerAbsence>,
    pending_actions: &'a mut Option<core::PendingActionCoverage>,
    cutoff_phase: &'a mut Option<core::TemporalCutoffPhase>,
}

fn run_selected(
    document: &Document,
    mut selected: Selection,
    selection: crate::SelectionInfo,
    pinned: Option<&Instance>,
    options: &crate::CheckOptions,
    meter: &core::Meter,
    observation: Option<Observation<'_>>,
) -> Result<CheckReport, Diagnostic> {
    #[cfg(feature = "branch-observation-study")]
    let (initialized, mut observation) = match observation {
        Some(Observation::Quality {
            triggers,
            initialized,
            temporal,
        }) => (
            Some(initialized),
            Some(Observation::Temporal(TemporalObservation {
                trigger_coverage: triggers,
                graph_reuse: None,
                quality: Some(temporal),
            })),
        ),
        other => (None, other),
    };
    #[cfg(not(feature = "branch-observation-study"))]
    let mut observation = observation;
    if !matches!(&selected.plan, SelectedQuery::Temporal { .. })
        && let Some(Observation::Temporal(observation)) = observation.as_mut()
    {
        *observation.trigger_coverage = TriggerCoverage::NotApplicable;
    }
    let mut report = match start_check(
        document,
        &mut selected,
        selection,
        options,
        pinned.is_some(),
        meter,
    )? {
        CheckStart::Ready(report) => report,
        CheckStart::Cutoff(report) => return Ok(report),
    };
    let pinned = if let Some(instance) = pinned {
        if instance.scope != selected.atoms {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                "pinned scope does not match scenario",
            ));
        }
        match decode_constants(&selected, &instance.bindings, meter) {
            Ok(values) => Some(values),
            Err(error) if error.kind == DiagnosticKind::Cutoff => {
                report.stats.work = meter.work();
                report.stats.structural_work = meter.work();
                return Ok(report);
            }
            Err(error) => return Err(error),
        }
    } else {
        None
    };

    let (instances, constants) = match &selected.plan {
        SelectedQuery::Structural {
            model,
            predicate,
            universal,
        } => {
            let checked = if let Some(values) = pinned.as_deref() {
                model.run_pinned(predicate, values, meter)
            } else if options.generation == crate::GenerationMode::Projected {
                model.run_projecting_unused(predicate, meter)
            } else {
                model.run(predicate, meter)
            };
            if checked.projected_axes != 0 {
                report.coverage = crate::Coverage::Projected;
            }
            let (outcome, constants) = match checked.verdict {
                core::StaticVerdict::Found(values) if *universal => {
                    (Outcome::Violation, Some(values))
                }
                core::StaticVerdict::Found(values) => (Outcome::InstanceFound, Some(values)),
                core::StaticVerdict::Unreachable if *universal => (Outcome::Holds, None),
                core::StaticVerdict::Unreachable => (Outcome::InstanceNotFound, None),
                core::StaticVerdict::Cutoff => (Outcome::Cutoff, None),
                core::StaticVerdict::NoInstance => return Err(no_instance()),
                core::StaticVerdict::Invalid(error) => {
                    return Err(match checked.axis_error {
                        Some((constant, limit)) => {
                            policy::axis_limit(&selected.constants[constant].0, limit)
                        }
                        None => invalid(error),
                    });
                }
                core::StaticVerdict::EvaluationError(error) => {
                    return Err(evaluation(error, meter.work()));
                }
            };
            report.outcome = outcome;
            (checked.instances, constants)
        }
        SelectedQuery::Behavior { model, query } => {
            let checked = match (observation, pinned.as_deref()) {
                (Some(Observation::CutoffProgress { progress, .. }), pinned) => {
                    let (checked, snapshot) =
                        model.run_with_invariant_progress(query, pinned, meter);
                    *progress = snapshot.map(CutoffProgress::Invariant);
                    checked
                }
                #[cfg(feature = "safety-orbit-study")]
                (Some(Observation::SafetyOrbits(participant)), None) => {
                    let checked = model
                        .run_safety_orbits(query, participant, meter)
                        .map_err(|_| unsupported_orbits())?;
                    report.coverage = crate::Coverage::Representatives;
                    checked
                }
                (_, Some(values)) => model.run_pinned(query, values, meter),
                _ => model.run(query, meter),
            };
            #[cfg(feature = "branch-observation-study")]
            if let Some(initialized) = initialized {
                *initialized = checked.instances.initialized;
            }
            apply_behavior_result(&selected, &mut report, checked)?
        }
        SelectedQuery::Temporal {
            model,
            query,
            response_binders,
        } => {
            let checked = match (observation, pinned.as_deref()) {
                (Some(Observation::Temporal(observation)), pinned) => {
                    let (checked, scans) = match (observation.graph_reuse, observation.quality) {
                        (Some(reuse), _) => reuse
                            .session(model, &selected.constants)
                            .check(query, pinned, meter),
                        (None, Some(quality)) => {
                            let observed =
                                model.run_temporal_with_quality_progress(query, pinned, meter);
                            *quality.pending_actions = Some(observed.pending_actions);
                            *quality.atom_trigger_absences = observed.atom_trigger_absences;
                            *quality.cutoff_phase = observed.cutoff_phase;
                            (observed.report, observed.coverage)
                        }
                        (None, None) => model.run_temporal_with_coverage(query, pinned, meter),
                    };
                    *observation.trigger_coverage = TriggerCoverage::Observed {
                        admissible_instances: checked.instances.admissible,
                        initialized_instances: checked.instances.initialized,
                        scans,
                    };
                    checked
                }
                (
                    Some(Observation::CutoffProgress {
                        progress,
                        include_temporal: true,
                    }),
                    pinned,
                ) => {
                    let (checked, phase) = model.run_temporal_with_progress(query, pinned, meter);
                    *progress = phase.map(CutoffProgress::Temporal);
                    checked
                }
                (_, Some(values)) => model.run_temporal_pinned(query, values, meter),
                _ => model.run_temporal(query, meter),
            };
            #[cfg(feature = "branch-observation-study")]
            if let Some(initialized) = initialized {
                *initialized = checked.instances.initialized;
            }
            report.outcome = match checked.verdict {
                core::TemporalVerdict::Holds => Outcome::Holds,
                core::TemporalVerdict::Violation(lasso) => {
                    let (witness, lasso) =
                        report::temporal_witness(&selected, response_binders, lasso)?;
                    report.witness = Some(witness);
                    report.lasso = Some(lasso);
                    Outcome::Violation
                }
                core::TemporalVerdict::Cutoff => Outcome::Cutoff,
                core::TemporalVerdict::NoInstance => return Err(no_instance()),
                core::TemporalVerdict::NoInitialState => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::NoInitialState,
                        format!(
                            "no initial state in {} of {} admissible configurations",
                            checked.instances.admissible - checked.instances.initialized,
                            checked.instances.admissible,
                        ),
                    ));
                }
                core::TemporalVerdict::NoFairBehavior => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::Evaluation,
                        "initialized graph has no fair behavior",
                    ));
                }
                core::TemporalVerdict::Invalid(error) => return Err(invalid(error)),
                core::TemporalVerdict::EvaluationError(error) => {
                    return Err(evaluation(error, meter.work()));
                }
            };
            report.stats.states = checked.stats.states as u64;
            report.stats.named_edges = checked.stats.named_edges;
            (checked.instances, checked.constants)
        }
    };
    finish_check(&selected, &mut report, instances, constants, meter.work());
    Ok(report)
}

enum CheckStart {
    Ready(CheckReport),
    Cutoff(CheckReport),
}

fn start_check(
    document: &Document,
    selected: &mut Selection,
    selection: crate::SelectionInfo,
    options: &crate::CheckOptions,
    pinned: bool,
    meter: &core::Meter,
) -> Result<CheckStart, Diagnostic> {
    let mut report = CheckReport {
        initialization_cutoff: None,
        execution: crate::ExecutionInfo {
            mode: options.execution,
            ..Default::default()
        },
        initialization_fallback: None,
        source_sha256: document.source_sha256.clone(),
        selection,
        // An expect clause claims a verdict over every admissible instance; one
        // pinned configuration may legitimately reach the other, so it is not judged.
        expectation: selected.expectation.filter(|_| !pinned),
        outcome: Outcome::Cutoff,
        stats: Stats::default(),
        engine: crate::GenerationEngine::Generic,
        coverage: crate::Coverage::Labeled,
        instance: None,
        witness: None,
        lasso: None,
    };
    let execution_model = match &mut selected.plan {
        SelectedQuery::Behavior { model, .. } => Some(model.as_mut()),
        SelectedQuery::Temporal { model, .. } => {
            Some(std::rc::Rc::get_mut(model).expect("new selection"))
        }
        SelectedQuery::Structural { .. } => None,
    };
    if let Some(model) = execution_model {
        model.set_execution(match options.execution {
            crate::ExecutionMode::Auto => core::ExecutionMode::Auto,
            crate::ExecutionMode::Enumerate => core::ExecutionMode::Enumerate,
        });
        let execution = model.execution_info();
        report.initialization_fallback = execution.initialization_fallback;
        report.execution = execution.into();
    }
    match configure(selected, options, pinned, meter) {
        Ok(engine) => report.engine = engine,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            report.stats.work = meter.work();
            report.stats.structural_work = meter.work();
            return Ok(CheckStart::Cutoff(report));
        }
        Err(mut error) => {
            error.span = document.tree.root().span();
            return Err(error);
        }
    }
    if options.symmetry.is_some() {
        report.coverage = crate::Coverage::Representatives;
    }
    Ok(CheckStart::Ready(report))
}

fn apply_behavior_result(
    selected: &Selection,
    report: &mut CheckReport,
    checked: core::InstanceReport,
) -> Result<(core::InstanceStats, Option<Vec<core::Value>>), Diagnostic> {
    report.initialization_cutoff = checked.initialization_cutoff;
    let (outcome, witness) = match checked.verdict {
        core::Verdict::Found(witness) => (Outcome::Found, Some(witness)),
        core::Verdict::Violation(witness) => (Outcome::Violation, Some(witness)),
        core::Verdict::Holds => (Outcome::Holds, None),
        core::Verdict::Unreachable => (Outcome::Unreachable, None),
        core::Verdict::Cutoff => (Outcome::Cutoff, None),
        core::Verdict::NoInstance => return Err(no_instance()),
        core::Verdict::NoInitialState => {
            return Err(Diagnostic::new(
                DiagnosticKind::NoInitialState,
                "no initial state",
            ));
        }
        core::Verdict::Invalid(error) => return Err(invalid(error)),
        core::Verdict::EvaluationError(error) => {
            return Err(evaluation(error, checked.stats.work));
        }
        core::Verdict::TransitionPredicateError(error) => {
            let mut diagnostic = evaluation(error, checked.stats.work);
            diagnostic.span = selected.transition_span.clone();
            return Err(diagnostic);
        }
    };
    report.outcome = outcome;
    report.witness = witness.map(|witness| report::witness(selected, witness));
    report.stats.states = checked.stats.states as u64;
    report.stats.named_edges = checked.stats.named_edges;
    Ok((checked.instances, checked.constants))
}

fn finish_check(
    selected: &Selection,
    report: &mut CheckReport,
    instances: core::InstanceStats,
    constants: Option<Vec<core::Value>>,
    work: u64,
) {
    report.stats.work = work;
    report.stats.structural_work = instances.structural_work;
    report.stats.transition_work = instances.transition_work;
    report.stats.candidates_started = instances.candidates;
    report.stats.admissible_instances = instances.admissible;
    report.instance = constants.map(|values| report::instance(selected, values));
}

pub(crate) fn no_instance() -> Diagnostic {
    Diagnostic::new(DiagnosticKind::NoInstance, "no admissible instance")
}

pub(crate) fn invalid(error: core::Diagnostic) -> Diagnostic {
    use core::{Diagnostic as CoreError, DomainError};
    let kind = match error {
        CoreError::Domain(DomainError::CardinalityOverflow | DomainError::Unbounded) => {
            DiagnosticKind::Unsupported
        }
        CoreError::Domain(DomainError::MaterializationLimit) | CoreError::StaticTypingLimit => {
            DiagnosticKind::Cutoff
        }
        _ => DiagnosticKind::Input,
    };
    Diagnostic::new(kind, format!("invalid query or instance: {error:?}"))
}

pub(crate) fn evaluation(error: core::Diagnostic, work: u64) -> Diagnostic {
    Diagnostic::new(
        evaluation_kind(error),
        format!("evaluation failed: {error:?} (work {work})"),
    )
}

#[cfg(test)]
mod fact_tests;
#[cfg(test)]
mod package_experiment;
#[cfg(test)]
mod package_scale;
#[cfg(test)]
mod package_tests;
#[cfg(test)]
mod rack_tests;

#[cfg(test)]
mod startup_tests;
