//! Bounded safety refinement of a pinned concrete model by a pinned abstraction.

use std::{convert::Infallible, sync::Arc};

use super::{Run, graph::Graph};
use crate::{
    CheckedTemplate, Diagnostic, Edge, Expr, Meter, Query, ReplayError, ReplayFailure, Sort, State,
    Value, Witness,
};

/// One model configuration and the ordinary state predicate it claims is safe.
pub struct RefinementModel<'a> {
    pub model: &'a CheckedTemplate,
    pub constants: &'a [Value],
    pub invariant: &'a Query,
}

/// The concrete value supplied to an abstract action parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefinementArgument {
    SourceField(usize),
    TargetField(usize),
    ActionArgument(usize),
}

/// How one concrete named action can implement a step in the abstraction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefinementAction {
    Stutter,
    Named {
        action: usize,
        arguments: Vec<RefinementArgument>,
        allow_stutter: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefinementMapping {
    /// One concrete field index per abstract field, in declaration order.
    pub fields: Vec<usize>,
    /// One explicit image per concrete named action, in declaration order.
    pub actions: Vec<RefinementAction>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RefinementFailures {
    pub count: u64,
    /// A shortest failing source prefix, extended by its failing edge if applicable.
    pub first: Option<Witness>,
}

impl RefinementFailures {
    fn record(&mut self, witness: impl FnOnce() -> Witness) {
        self.count = self.count.saturating_add(1);
        if self.first.is_none() {
            self.first = Some(witness());
        }
    }
}

/// Evidence from exhausting the concrete graph and validating each retained prefix.
#[derive(Debug, PartialEq, Eq)]
pub struct RefinementReport {
    pub states: usize,
    pub named_edges: u64,
    pub initial: RefinementFailures,
    pub transitions: RefinementFailures,
    /// Concrete unsafe states whose images satisfy the abstract safety predicate.
    pub safety: RefinementFailures,
    pub work: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RefinementError {
    InvalidMapping,
    Model(ReplayError),
}

impl From<ReplayError> for RefinementError {
    fn from(error: ReplayError) -> Self {
        Self::Model(error)
    }
}

impl From<Diagnostic> for RefinementError {
    fn from(error: Diagnostic) -> Self {
        Self::Model(error.into())
    }
}

/// Check initial-state simulation, named-step simulation, and transfer of a
/// state safety predicate under one work allowance. A cutoff supplies no
/// completed report. The abstract state predicate is evaluated on projected
/// states. This function does not prove that it holds on the abstract graph.
pub fn check_refinement(
    concrete_input: RefinementModel<'_>,
    abstract_input: RefinementModel<'_>,
    mapping: &RefinementMapping,
    meter: &Meter,
) -> Result<RefinementReport, RefinementError> {
    let concrete_safe = invariant(&concrete_input)?;
    let abstract_safe = invariant(&abstract_input)?;
    let concrete_template = concrete_input.model;
    let abstract_template = abstract_input.model;
    validate_mapping(concrete_template, abstract_template, mapping, meter)?;
    let concrete = concrete_template.bind(concrete_input.constants);
    let abstraction = abstract_template.bind(abstract_input.constants);
    for (input, bound) in [
        (&concrete_input, &concrete),
        (&abstract_input, &abstraction),
    ] {
        input
            .model
            .validate_pinned_constants(input.constants, meter)
            .map_err(|error| {
                if error == Diagnostic::InvalidPinnedConstants {
                    ReplayError::BadInstance
                } else {
                    error.into()
                }
            })?;
    }
    let concrete = concrete_template.bind(concrete_input.constants);
    let abstraction = abstract_template.bind(abstract_input.constants);
    concrete.check_replay_instance(concrete_input.invariant, meter)?;
    abstraction.check_replay_instance(abstract_input.invariant, meter)?;

    concrete_template.execution.charge(meter)?;
    let mut run = Run::new(meter);
    let graph = Graph::build(&concrete, &mut run)?;
    if !run.initialized {
        return Err(ReplayError::NoInitialState.into());
    }
    let projected = (0..run.states.len())
        .map(|index| {
            meter.charge()?;
            let state = run.states.get(index);
            mapping
                .fields
                .iter()
                .map(|&field| {
                    meter.charge()?;
                    let value = &state[field];
                    value.account_nodes(&mut 0, Some(meter))?;
                    Ok(value.clone())
                })
                .collect::<Result<State, Diagnostic>>()
        })
        .collect::<Result<Vec<_>, Diagnostic>>()?;
    let mut report = RefinementReport {
        states: projected.len(),
        named_edges: run.stats.named_edges,
        initial: RefinementFailures::default(),
        transitions: RefinementFailures::default(),
        safety: RefinementFailures::default(),
        work: 0,
    };
    for (index, image) in projected.iter().enumerate() {
        meter.charge()?;
        let state = run.states.get(index);
        let witness = || run.witness(index, &concrete_template.actions);
        if run.parents[index].is_none()
            && !abstract_template.init.predicate(&mut abstraction.context(
                image,
                &[],
                &[],
                Some(meter),
            ))?
        {
            report.initial.record(witness);
        }
        let remains_safe =
            concrete_safe.predicate(&mut concrete.context(&state, &[], &[], Some(meter)))?;
        let mapped_safe =
            abstract_safe.predicate(&mut abstraction.context(image, &[], &[], Some(meter)))?;
        if !remains_safe && mapped_safe {
            report.safety.record(witness);
        }
        for link in &graph.outgoing[index] {
            meter.charge()?;
            let Some(call) = &link.label else { continue };
            let target_index = link.target.index();
            let image_target = &projected[target_index];
            let action = &mapping.actions[call.action];
            let allowed = match action {
                RefinementAction::Stutter => image == image_target,
                RefinementAction::Named {
                    allow_stutter: true,
                    ..
                } if image == image_target => true,
                RefinementAction::Named {
                    action, arguments, ..
                } => {
                    let target = run.states.get(target_index);
                    let mut bindings = Vec::with_capacity(arguments.len());
                    for argument in arguments {
                        meter.charge()?;
                        let value = match *argument {
                            RefinementArgument::SourceField(field) => &state[field],
                            RefinementArgument::TargetField(field) => &target[field],
                            RefinementArgument::ActionArgument(argument) => {
                                &call.bindings[argument]
                            }
                        };
                        value.account_nodes(&mut 0, Some(meter))?;
                        bindings.push(value.clone());
                    }
                    abstraction.allows_metered(
                        image,
                        &Edge {
                            action: *action,
                            name: Arc::clone(&abstract_template.actions[*action].name),
                            bindings,
                            target: image_target.clone(),
                        },
                        Some(meter),
                    )?
                }
            };
            if !allowed {
                report.transitions.record(|| {
                    let mut prefix = witness();
                    prefix.edges.push(Edge {
                        action: call.action,
                        name: Arc::clone(&concrete_template.actions[call.action].name),
                        bindings: call.bindings.clone(),
                        target: run.states.get(target_index),
                    });
                    prefix
                });
            }
        }
    }

    let reachable = Query::Reachable(Expr::Literal(Sort::Bool, Value::Bool(true)));
    for failure in [&report.initial, &report.transitions, &report.safety] {
        if let Some(prefix) = &failure.first {
            concrete_template
                .validate_pinned_path(
                    &reachable,
                    concrete_input.constants,
                    &prefix.initial,
                    prefix.edges.iter().map(Ok::<_, Infallible>),
                    meter,
                )
                .map_err(|error| match error {
                    ReplayFailure::Validation(error) => error,
                    ReplayFailure::Decode(never) => match never {},
                })?;
        }
    }
    report.work = meter.work();
    Ok(report)
}

fn invariant<'a>(input: &RefinementModel<'a>) -> Result<&'a Expr, RefinementError> {
    match input.invariant {
        Query::Invariant(expression) => Ok(expression),
        _ => Err(RefinementError::Model(ReplayError::InvalidQuery(
            Diagnostic::InvalidRead,
        ))),
    }
}

fn validate_mapping(
    concrete: &CheckedTemplate,
    abstraction: &CheckedTemplate,
    mapping: &RefinementMapping,
    meter: &Meter,
) -> Result<(), RefinementError> {
    let invalid = RefinementError::InvalidMapping;
    if mapping.fields.len() != abstraction.variables.len()
        || mapping.actions.len() != concrete.actions.len()
    {
        return Err(invalid);
    }
    for (&field, expected) in mapping.fields.iter().zip(&abstraction.variables) {
        meter.charge()?;
        if concrete.variables.get(field) != Some(expected) {
            return Err(invalid);
        }
    }
    for (source, action) in concrete.actions.iter().zip(&mapping.actions) {
        meter.charge()?;
        let RefinementAction::Named {
            action, arguments, ..
        } = action
        else {
            continue;
        };
        let target = abstraction
            .actions
            .get(*action)
            .ok_or(RefinementError::InvalidMapping)?;
        if arguments.len() != target.parameters.len() {
            return Err(invalid);
        }
        for (argument, parameter) in arguments.iter().zip(&target.parameters) {
            meter.charge()?;
            let sort = match *argument {
                RefinementArgument::SourceField(field) | RefinementArgument::TargetField(field) => {
                    concrete.variables.get(field)
                }
                RefinementArgument::ActionArgument(argument) => source.parameters.get(argument),
            };
            if sort != Some(parameter) {
                return Err(invalid);
            }
        }
    }
    Ok(())
}
