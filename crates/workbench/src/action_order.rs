//! Native safety checks over observed action order in one pinned instance.
use model_workbench_core as core;

use crate::bindings::decode;
use crate::elaborate::{SelectedQuery, Selection, elaborate_action_order};
use crate::queries::{check_meter, configure, decode_constants, evaluation, invalid, no_instance};
use crate::trace::{bad_trace, decode_edge, replay_error, replay_input};
use crate::{
    Binding, CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, ExecutionMode,
    Instance, OrderFailureSteps, ReplayOptions, Witness, report,
};

/// A named update with values in declaration parameter order.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundedAction {
    pub name: String,
    pub arguments: Vec<Binding>,
}

/// When a signal occurs and its source state satisfies the named predicate,
/// forbid the selected timer until the selected restart occurs.
///
/// The three grounded updates must be distinct. A named update can occur
/// without changing the state. Repeated signals while pending coalesce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionOrderSpec {
    pub trigger: String,
    pub signal: GroundedAction,
    pub restart: GroundedAction,
    pub timer: GroundedAction,
}

/// A finite counterexample bound to its exact model and monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionOrderEvidence {
    pub source_sha256: String,
    pub scenario: String,
    pub instance: Instance,
    pub spec: ActionOrderSpec,
    pub witness: Witness,
    pub failure: OrderFailureSteps,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionOrderVerdict {
    Holds,
    Violation(Box<ActionOrderEvidence>),
    Cutoff,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionOrderReport {
    pub verdict: ActionOrderVerdict,
    /// Discovered pairs of model state and pending status.
    pub product_states: usize,
    /// Named edges examined, including updates that leave the state unchanged.
    pub named_edges: u64,
    pub work: u64,
}

/// Check the selected order over every reachable prefix of a pinned instance.
/// A complete pass means no timer-first prefix exists. Reachability of the
/// signal and eventual restart are separate questions.
pub fn check_action_order(
    document: &Document,
    scenario: &str,
    instance: &Instance,
    spec: &ActionOrderSpec,
    options: &CheckOptions,
) -> Result<ActionOrderReport, Diagnostic> {
    let meter = check_meter(options);
    let mut selected = elaborate_action_order(
        document.tree.root(),
        scenario,
        &spec.trigger,
        options.storage,
    )?;
    configure(&mut selected, options, true, &meter)?;
    match resolve(&selected, instance, spec, &meter) {
        Ok((constants, order)) => {
            let SelectedQuery::Behavior { model, query } = &mut selected.plan else {
                unreachable!("action-order elaboration produces a state predicate");
            };
            model.set_execution(match options.execution {
                ExecutionMode::Auto => core::ExecutionMode::Auto,
                ExecutionMode::Enumerate => core::ExecutionMode::Enumerate,
            });
            let (result, failure) =
                model.run_action_order_pinned(query, &order, &constants, &meter);
            let verdict = match result.verdict {
                core::Verdict::Holds => ActionOrderVerdict::Holds,
                core::Verdict::Violation(witness) => {
                    ActionOrderVerdict::Violation(Box::new(ActionOrderEvidence {
                        source_sha256: document.source_sha256.clone(),
                        scenario: scenario.to_owned(),
                        instance: instance.clone(),
                        spec: spec.clone(),
                        witness: report::witness(&selected, witness),
                        failure: failure.expect("order violation records its failing edges"),
                    }))
                }
                core::Verdict::Cutoff => ActionOrderVerdict::Cutoff,
                core::Verdict::NoInstance => return Err(no_instance()),
                core::Verdict::NoInitialState => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::NoInitialState,
                        "no initial state",
                    ));
                }
                core::Verdict::Invalid(core::Diagnostic::InvalidLiteral) => {
                    return Err(input(
                        "action order requires distinct, correctly typed grounded updates",
                    ));
                }
                core::Verdict::Invalid(error) => return Err(invalid(error)),
                core::Verdict::EvaluationError(error) => {
                    return Err(evaluation(error, meter.work()));
                }
                core::Verdict::Found(_)
                | core::Verdict::Unreachable
                | core::Verdict::TransitionPredicateError(_) => {
                    unreachable!("an action-order check returns safety verdicts")
                }
            };
            Ok(ActionOrderReport {
                verdict,
                product_states: result.stats.states,
                named_edges: result.stats.named_edges,
                work: result.stats.work,
            })
        }
        Err(error) if error.kind == DiagnosticKind::Cutoff => Ok(ActionOrderReport {
            verdict: ActionOrderVerdict::Cutoff,
            product_states: 0,
            named_edges: 0,
            work: meter.work(),
        }),
        Err(error) => Err(error),
    }
}

/// Revalidate an in-memory violation against the caller's exact query and
/// return the replay's charged work. A changed model or monitor is rejected
/// before consuming witness edges.
pub fn replay_action_order(
    document: &Document,
    scenario: &str,
    instance: &Instance,
    spec: &ActionOrderSpec,
    evidence: &ActionOrderEvidence,
    options: &ReplayOptions,
) -> Result<u64, Diagnostic> {
    let _phase = crate::observe::span(crate::observe::Phase::Replay);
    if evidence.source_sha256 != document.source_sha256 || evidence.scenario != scenario {
        return Err(bad_trace(
            "order evidence does not match the requested model or scenario",
        ));
    }
    let meter = core::Meter::new(Some(options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT)));
    let selected = elaborate_action_order(
        document.tree.root(),
        scenario,
        &spec.trigger,
        options.storage,
    )?;
    let (constants, order) = resolve(&selected, instance, spec, &meter).map_err(replay_input)?;
    // Decoding bounds the depth of the caller's bindings before comparing
    // them with arbitrary in-memory evidence.
    if &evidence.instance != instance || &evidence.spec != spec {
        return Err(bad_trace(
            "order evidence does not match the requested instance or monitor",
        ));
    }
    let SelectedQuery::Behavior { model, query } = &selected.plan else {
        unreachable!("action-order elaboration produces a state predicate");
    };
    let witness = &evidence.witness;
    let initial = decode(
        &selected.atoms,
        &selected.variables,
        &witness.initial,
        &meter,
    )
    .map_err(replay_input)?;
    let edges = witness
        .steps
        .iter()
        .map(|step| decode_edge(&selected, step, &meter).map_err(replay_input));
    let verified = model
        .validate_action_order_pinned_path(query, &order, &constants, &initial, edges, &meter)
        .map_err(|error| match error {
            core::ReplayFailure::Decode(error) => error,
            core::ReplayFailure::Validation(error) => replay_error(error, meter.work()),
        })?;
    if verified != evidence.failure {
        return Err(bad_trace(
            "order evidence has incorrect signal or timer indices",
        ));
    }
    Ok(meter.work())
}

fn resolve(
    selected: &Selection,
    instance: &Instance,
    spec: &ActionOrderSpec,
    meter: &core::Meter,
) -> Result<(Vec<core::Value>, core::ActionOrder), Diagnostic> {
    if instance.scope != selected.atoms {
        return Err(input("pinned scope does not match scenario"));
    }
    let constants = decode_constants(selected, &instance.bindings, meter)?;
    let resolve = |grounded: &GroundedAction| -> Result<core::GroundedUpdate, Diagnostic> {
        let (action, definition) = selected
            .actions
            .iter()
            .enumerate()
            .find(|(_, definition)| definition.name == grounded.name)
            .ok_or_else(|| input(format!("unknown action {}", grounded.name)))?;
        let bindings = decode(
            &selected.atoms,
            &definition.parameters,
            &grounded.arguments,
            meter,
        )?;
        Ok(core::GroundedUpdate { action, bindings })
    };
    let order = core::ActionOrder {
        signal: resolve(&spec.signal)?,
        restart: resolve(&spec.restart)?,
        timer: resolve(&spec.timer)?,
    };
    Ok((constants, order))
}

fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
