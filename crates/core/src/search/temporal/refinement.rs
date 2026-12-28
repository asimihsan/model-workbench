//! Bounded safety refinement of a pinned concrete model by a pinned abstraction.

use std::{convert::Infallible, sync::Arc};

use super::{Bound, Run, graph::Graph};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefinementObligation {
    Initial,
    Transition,
    Safety,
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
    let (concrete, abstraction) = bind_pair(&concrete_input, &abstract_input, mapping, meter)?;

    concrete_template.execution.charge(meter)?;
    let mut run = Run::new(meter);
    let graph = Graph::build(&concrete, &mut run)?;
    if !run.initialized {
        return Err(ReplayError::NoInitialState.into());
    }
    let projected = (0..run.states.len())
        .map(|index| {
            meter.charge()?;
            project(&run.states.get(index), mapping, meter)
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
            let allowed = maps_step(
                &abstraction,
                action,
                &state,
                || run.states.get(target_index),
                &call.bindings,
                (image, image_target),
                meter,
            )?;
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

    for failure in [&report.initial, &report.transitions, &report.safety] {
        if let Some(prefix) = &failure.first {
            validate_concrete_path(&concrete_input, prefix, meter)?;
        }
    }
    report.work = meter.work();
    Ok(report)
}

/// Validate an exact concrete prefix and re-evaluate its claimed failed
/// obligation without searching for other reachable states.
pub fn replay_refinement_prefix(
    concrete_input: RefinementModel<'_>,
    abstract_input: RefinementModel<'_>,
    mapping: &RefinementMapping,
    obligation: RefinementObligation,
    prefix: &Witness,
    meter: &Meter,
) -> Result<(), RefinementError> {
    let concrete_safe = invariant(&concrete_input)?;
    let abstract_safe = invariant(&abstract_input)?;
    let (concrete, abstraction) = bind_pair(&concrete_input, &abstract_input, mapping, meter)?;
    validate_concrete_path(&concrete_input, prefix, meter)?;
    let target = prefix
        .edges
        .last()
        .map_or(&prefix.initial, |edge| &edge.target);
    let image = project(target, mapping, meter)?;
    let failed = match obligation {
        RefinementObligation::Initial => {
            prefix.edges.is_empty()
                && !abstract_input
                    .model
                    .init
                    .predicate(&mut abstraction.context(&image, &[], &[], Some(meter)))?
        }
        RefinementObligation::Transition => {
            let Some((edge, before)) = prefix.edges.split_last() else {
                return Err(ReplayError::BadEndpoint.into());
            };
            let source = before.last().map_or(&prefix.initial, |edge| &edge.target);
            let source_image = project(source, mapping, meter)?;
            !maps_step(
                &abstraction,
                &mapping.actions[edge.action],
                source,
                || target.clone(),
                &edge.bindings,
                (&source_image, &image),
                meter,
            )?
        }
        RefinementObligation::Safety => {
            let concrete_holds =
                concrete_safe.predicate(&mut concrete.context(target, &[], &[], Some(meter)))?;
            let abstract_holds =
                abstract_safe.predicate(&mut abstraction.context(&image, &[], &[], Some(meter)))?;
            !concrete_holds && abstract_holds
        }
    };
    if failed {
        Ok(())
    } else {
        Err(ReplayError::BadEndpoint.into())
    }
}

fn bind_pair<'a, 'b>(
    concrete: &RefinementModel<'a>,
    abstraction: &RefinementModel<'b>,
    mapping: &RefinementMapping,
    meter: &Meter,
) -> Result<(Bound<'a>, Bound<'b>), RefinementError> {
    validate_mapping(concrete.model, abstraction.model, mapping, meter)?;
    for input in [concrete, abstraction] {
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
    let left = concrete.model.bind(concrete.constants);
    let right = abstraction.model.bind(abstraction.constants);
    left.check_replay_instance(concrete.invariant, meter)?;
    right.check_replay_instance(abstraction.invariant, meter)?;
    Ok((left, right))
}

fn project(state: &State, mapping: &RefinementMapping, meter: &Meter) -> Result<State, Diagnostic> {
    mapping
        .fields
        .iter()
        .map(|&field| {
            meter.charge()?;
            let value = &state[field];
            value.account_nodes(&mut 0, Some(meter))?;
            Ok(value.clone())
        })
        .collect()
}

fn maps_step(
    abstraction: &Bound<'_>,
    action: &RefinementAction,
    source: &State,
    target: impl FnOnce() -> State,
    concrete_arguments: &[Value],
    (image, destination): (&State, &State),
    meter: &Meter,
) -> Result<bool, Diagnostic> {
    match action {
        RefinementAction::Stutter => Ok(image == destination),
        RefinementAction::Named {
            allow_stutter: true,
            ..
        } if image == destination => Ok(true),
        RefinementAction::Named {
            action, arguments, ..
        } => {
            let target = target();
            let mut bindings = Vec::with_capacity(arguments.len());
            for argument in arguments {
                meter.charge()?;
                let value = match *argument {
                    RefinementArgument::SourceField(field) => &source[field],
                    RefinementArgument::TargetField(field) => &target[field],
                    RefinementArgument::ActionArgument(argument) => &concrete_arguments[argument],
                };
                value.account_nodes(&mut 0, Some(meter))?;
                bindings.push(value.clone());
            }
            abstraction.allows_metered(
                image,
                &Edge {
                    action: *action,
                    name: Arc::clone(&abstraction.template.actions[*action].name),
                    bindings,
                    target: destination.clone(),
                },
                Some(meter),
            )
        }
    }
}

fn validate_concrete_path(
    concrete: &RefinementModel<'_>,
    prefix: &Witness,
    meter: &Meter,
) -> Result<(), ReplayError> {
    let reachable = Query::Reachable(Expr::Literal(Sort::Bool, Value::Bool(true)));
    concrete
        .model
        .validate_pinned_path(
            &reachable,
            concrete.constants,
            &prefix.initial,
            prefix.edges.iter().map(Ok::<_, Infallible>),
            meter,
        )
        .map_err(|error| match error {
            ReplayFailure::Validation(error) => error,
            ReplayFailure::Decode(never) => match never {},
        })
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
