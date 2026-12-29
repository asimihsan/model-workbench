use std::{borrow::Borrow, convert::Infallible};

use super::{Bound, CheckedModel, CheckedTemplate, Edge, Query, State, Step, Witness};
use crate::budget::Meter;
use crate::{Diagnostic, Expr, Sort, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayError {
    Cutoff,
    NoInstance,
    BadInstance,
    NoInitialState,
    BadInitial,
    /// The zero-based index of an illegal witness edge.
    BadEdge(usize),
    BadEndpoint,
    BadLasso,
    InvalidQuery(Diagnostic),
    Evaluation(Diagnostic),
}

impl ReplayError {
    pub(super) fn invalid_query(error: Diagnostic) -> Self {
        if error == Diagnostic::WorkLimit {
            Self::Cutoff
        } else {
            Self::InvalidQuery(error)
        }
    }
}

/// Failure to decode a supplied edge or validate a model path.
#[derive(Debug, PartialEq, Eq)]
pub enum ReplayFailure<E> {
    Decode(E),
    Validation(ReplayError),
}

impl<E> From<ReplayError> for ReplayFailure<E> {
    fn from(error: ReplayError) -> Self {
        Self::Validation(error)
    }
}

impl From<Diagnostic> for ReplayError {
    fn from(error: Diagnostic) -> Self {
        if error == Diagnostic::WorkLimit {
            Self::Cutoff
        } else {
            Self::Evaluation(error)
        }
    }
}

pub(super) fn typed(
    sorts: &[Sort],
    values: &[Value],
    meter: Option<&Meter>,
) -> Result<bool, Diagnostic> {
    if sorts.len() != values.len() {
        return Ok(false);
    }
    for (sort, value) in sorts.iter().zip(values) {
        match value.account_nodes(&mut 0, meter) {
            Err(Diagnostic::Domain(_)) => return Ok(false),
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        if !sort.accepts(value) {
            return Ok(false);
        }
    }
    Ok(true)
}

impl CheckedModel {
    /// Re-evaluate a named edge against the checked model's action relation.
    pub fn allows(&self, source: &State, edge: &Edge) -> Result<bool, Diagnostic> {
        self.bound().allows_metered(source, edge, None)
    }

    /// Validate the supplied initial state, edges, and endpoint with one work budget.
    pub fn validate_witness(
        &self,
        query: &Query,
        witness: &Witness,
        limit: Option<u64>,
    ) -> (Result<(), ReplayError>, u64) {
        let meter = Meter::new(limit);
        let edges = witness.edges.iter().map(Ok::<_, Infallible>);
        let result = match self.validate_path(query, &witness.initial, edges, &meter) {
            Ok(()) => Ok(()),
            Err(ReplayFailure::Validation(error)) => Err(error),
            Err(ReplayFailure::Decode(impossible)) => match impossible {},
        };
        (result, meter.work())
    }

    /// Validate a path, pulling decoded edges one at a time under the shared budget.
    pub fn validate_path<T: Borrow<Edge>, E>(
        &self,
        query: &Query,
        initial: &State,
        edges: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<(), ReplayFailure<E>> {
        self.bound().validate_path(query, initial, edges, meter)
    }
}

impl CheckedTemplate {
    /// Validate the declaration index and argument sorts of one named call.
    pub fn accepts_call(
        &self,
        call: &super::GroundedUpdate,
        meter: &Meter,
    ) -> Result<bool, Diagnostic> {
        meter.charge()?;
        match self.actions.get(call.action) {
            Some(action) => typed(&action.parameters, &call.bindings, Some(meter)),
            None => Ok(false),
        }
    }

    /// Validate a path against the scenario's already checked fixed constants.
    pub fn validate_fixed_path<T: Borrow<Edge>, E>(
        &self,
        query: &Query,
        initial: &State,
        edges: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<(), ReplayFailure<E>> {
        let constants = self
            .static_part
            .fixed
            .iter()
            .cloned()
            .collect::<Option<Vec<_>>>()
            .ok_or(ReplayError::BadInstance)?;
        self.bind(&constants)
            .validate_path(query, initial, edges, meter)
    }

    /// Validate pinned constants before consuming any replay edge.
    pub fn validate_pinned_path<T: Borrow<Edge>, E>(
        &self,
        query: &Query,
        constants: &[Value],
        initial: &State,
        edges: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<(), ReplayFailure<E>> {
        self.static_part
            .validate_pin(constants, meter)
            .map_err(|error| {
                if error == Diagnostic::InvalidPinnedConstants {
                    ReplayError::BadInstance
                } else {
                    ReplayError::from(error)
                }
            })?;
        self.bind(constants)
            .validate_path(query, initial, edges, meter)
    }
}

impl Bound<'_> {
    pub(super) fn allows_metered(
        &self,
        source: &State,
        edge: &Edge,
        meter: Option<&Meter>,
    ) -> Result<bool, Diagnostic> {
        if let Some(meter) = meter {
            meter.charge()?;
        }
        let Some(action) = self.template.actions.get(edge.action) else {
            return Ok(false);
        };
        if action.name != edge.name
            || !typed(&action.parameters, &edge.bindings, meter)?
            || !typed(&self.template.variables, source, meter)?
            || !typed(&self.template.variables, &edge.target, meter)?
        {
            return Ok(false);
        }
        match &action.step {
            Step::Update { guard, writes } => Ok(self
                .update(
                    source,
                    &edge.bindings,
                    &action.parameters,
                    guard,
                    writes,
                    meter,
                )?
                .as_ref()
                == Some(&edge.target)),
            Step::Relation(expr) => expr.predicate(
                &mut self
                    .context(source, &edge.target, &edge.bindings, meter)
                    .with_binding_sorts(&action.parameters),
            ),
        }
    }

    pub(super) fn validate_path<T: Borrow<Edge>, E>(
        &self,
        query: &Query,
        initial: &State,
        edges: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<(), ReplayFailure<E>> {
        self.replay_initial(query, initial, meter)?;
        let mut previous: Option<T> = None;
        let mut penultimate: Option<T> = None;
        for (ordinal, edge) in edges.into_iter().enumerate() {
            let edge = edge.map_err(ReplayFailure::Decode)?;
            let source = previous
                .as_ref()
                .map_or(initial, |edge| &edge.borrow().target);
            if !self
                .allows_metered(source, edge.borrow(), Some(meter))
                .map_err(ReplayError::from)?
            {
                return Err(ReplayError::BadEdge(ordinal).into());
            }
            if query.is_transition() {
                penultimate = previous.take();
            }
            previous = Some(edge);
        }
        let target = previous
            .as_ref()
            .map_or(initial, |edge| &edge.borrow().target);
        let (source, next) = if query.is_transition() {
            if previous.is_none() {
                return Err(ReplayError::BadEndpoint.into());
            }
            let source = penultimate
                .as_ref()
                .map_or(initial, |edge| &edge.borrow().target);
            (source, target.as_slice())
        } else {
            (target, &[][..])
        };
        if query
            .expression()
            .predicate(&mut self.context(source, next, &[], Some(meter)))
            .map_err(ReplayError::from)?
            != query.is_invariant()
        {
            Ok(())
        } else {
            Err(ReplayError::BadEndpoint.into())
        }
    }

    pub(super) fn replay_initial(
        &self,
        query: &Query,
        initial: &State,
        meter: &Meter,
    ) -> Result<(), ReplayError> {
        self.check_replay_instance(query, meter)?;
        self.validate_initial(initial, meter)
    }

    pub(super) fn check_replay_instance(
        &self,
        query: &Query,
        meter: &Meter,
    ) -> Result<(), ReplayError> {
        self.template
            .check_query_metered(query, Some(meter))
            .map_err(ReplayError::invalid_query)?;
        if !self.admissible_instance(meter)? {
            return Err(ReplayError::NoInstance);
        }
        Ok(())
    }

    pub(super) fn validate_initial(
        &self,
        initial: &State,
        meter: &Meter,
    ) -> Result<(), ReplayError> {
        if self.admits_replay_initial(initial, meter)? {
            Ok(())
        } else {
            Err(ReplayError::BadInitial)
        }
    }

    pub(super) fn admits_replay_initial(
        &self,
        initial: &State,
        meter: &Meter,
    ) -> Result<bool, ReplayError> {
        meter.charge()?;
        if self.template.widths.contains(&0)
            || matches!(
                &self.template.init,
                Expr::Literal(Sort::Bool, value) if value.kind() == crate::ValueRef::Bool(false)
            )
        {
            return Err(ReplayError::NoInitialState);
        }
        if !typed(&self.template.variables, initial, Some(meter))? {
            return Err(ReplayError::BadInitial);
        }
        Ok(self.initial_predicate(initial, meter)?)
    }

    fn initial_predicate(&self, state: &State, meter: &Meter) -> Result<bool, Diagnostic> {
        self.template
            .init
            .predicate(&mut self.context(state, &[], &[], Some(meter)))
    }
}
