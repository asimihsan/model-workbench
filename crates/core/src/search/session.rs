//! Evaluate bounded operations against one validated instance.
use super::{Bound, CheckedTemplate, Edge, GroundedUpdate, Query, ReplayError, Run, State};
use crate::{Diagnostic, Expr, Meter, Value};
use std::ops::ControlFlow;

#[derive(Debug, PartialEq, Eq)]
pub enum StateChoice {
    None,
    Unique(State),
    Ambiguous,
}

impl StateChoice {
    fn record(&mut self, state: State) -> ControlFlow<()> {
        if matches!(self, Self::None) {
            *self = Self::Unique(state);
            ControlFlow::Continue(())
        } else {
            *self = Self::Ambiguous;
            ControlFlow::Break(())
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GroundedStepError {
    InvalidCall,
    Evaluation(ReplayError),
}

pub enum ObservationScanError<E> {
    Model(GroundedStepError),
    Observer(E),
}

pub struct PinnedExecution<'a> {
    bound: Bound<'a>,
    invariant: &'a Expr,
}

impl CheckedTemplate {
    /// Whether every grounded action has at most one destination by construction.
    pub fn only_guarded_updates(&self) -> bool {
        self.actions
            .iter()
            .all(|action| matches!(action.step, super::Step::Update { .. }))
    }

    /// Check a decoded value against the selected state field's declared domain.
    pub fn accepts_state_field(
        &self,
        index: usize,
        value: &Value,
        meter: &Meter,
    ) -> Result<bool, Diagnostic> {
        meter.charge()?;
        let Some(sort) = self.variables.get(index) else {
            return Ok(false);
        };
        super::replay::typed(
            std::slice::from_ref(sort),
            std::slice::from_ref(value),
            Some(meter),
        )
    }

    /// Validate the pin, static facts and selected invariant once for a group of operations.
    pub fn pinned_execution<'a>(
        &'a self,
        query: &'a Query,
        constants: &'a [Value],
        meter: &Meter,
    ) -> Result<PinnedExecution<'a>, ReplayError> {
        let Query::Invariant(invariant) = query else {
            return Err(ReplayError::InvalidQuery(crate::Diagnostic::InvalidLiteral));
        };
        self.validate_pinned_constants(constants, meter)
            .map_err(|error| {
                if error == crate::Diagnostic::InvalidPinnedConstants {
                    ReplayError::BadInstance
                } else {
                    error.into()
                }
            })?;
        let bound = self.bind(constants);
        bound.check_replay_instance(query, meter)?;
        self.execution.charge(meter)?;
        Ok(PinnedExecution { bound, invariant })
    }
}

impl PinnedExecution<'_> {
    pub fn initial_states(&self, meter: &Meter) -> Result<Vec<State>, ReplayError> {
        let mut states = Vec::new();
        let _ = self.bound.visit_initial(meter, |state| {
            collect_row(&mut states, state)?;
            Ok(ControlFlow::<()>::Continue(()))
        })?;
        Ok(states)
    }

    /// Establish zero, one or multiple initial states under the supplied allowance.
    pub fn unique_initial(&self, meter: &Meter) -> Result<StateChoice, ReplayError> {
        let mut choice = StateChoice::None;
        let _ = self
            .bound
            .visit_initial(meter, |state| Ok(choice.record(state)))?;
        Ok(choice)
    }

    pub fn validate_initial(&self, state: &State, meter: &Meter) -> Result<(), ReplayError> {
        self.bound.validate_initial(state, meter)
    }

    /// Stream named transitions in declaration and binding order. A break
    /// leaves all later guards and targets unevaluated and uncharged.
    pub fn visit_enabled_edges<B>(
        &self,
        state: &State,
        meter: &Meter,
        mut visit: impl FnMut(Edge) -> ControlFlow<B>,
    ) -> Result<ControlFlow<B>, ReplayError> {
        self.validate_state(state, meter)?;
        Ok(self
            .bound
            .visit_named(state, &mut Run::new(meter), |_, edge| Ok(visit(edge)))?)
    }

    pub fn enabled_edges(&self, state: &State, meter: &Meter) -> Result<Vec<Edge>, ReplayError> {
        self.validate_state(state, meter)?;
        let mut edges = Vec::new();
        let _ = self
            .bound
            .visit_named(state, &mut Run::new(meter), |_, edge| {
                collect_row(&mut edges, edge)?;
                Ok(ControlFlow::<()>::Continue(()))
            })?;
        Ok(edges)
    }

    pub fn evaluate(&self, state: &State, meter: &Meter) -> Result<bool, ReplayError> {
        self.validate_state(state, meter)?;
        Ok(self
            .invariant
            .predicate(&mut self.bound.context(state, &[], &[], Some(meter)))?)
    }

    /// Evaluate another state query using this execution's bound constants.
    ///
    /// Type-check the supplied query under the same allowance before reading the state.
    pub fn evaluate_state_query(
        &self,
        query: &Query,
        state: &State,
        meter: &Meter,
    ) -> Result<bool, ReplayError> {
        self.bound
            .template
            .check_query_metered(query, Some(meter))
            .map_err(ReplayError::invalid_query)?;
        self.validate_state(state, meter)?;
        if query.is_transition() {
            return Err(ReplayError::InvalidQuery(Diagnostic::InvalidRead));
        }
        let predicate = query.expression();
        Ok(predicate.predicate(&mut self.bound.context(state, &[], &[], Some(meter)))?)
    }

    pub fn grounded_destination(
        &self,
        state: &State,
        call: &GroundedUpdate,
        meter: &Meter,
    ) -> Result<StateChoice, GroundedStepError> {
        self.validate_grounded_call(state, call, meter)?;
        let mut choice = StateChoice::None;
        let _ = self
            .bound
            .visit_targets(call.action, state, &call.bindings, meter, |target| {
                Ok(choice.record(target))
            })
            .map_err(grounded_evaluation)?;
        Ok(choice)
    }

    /// Scan initial valuations without materializing rejected observations.
    pub fn scan_initial<E>(
        &self,
        meter: &Meter,
        mut observe: impl FnMut(State) -> Result<(), E>,
    ) -> Result<(), ObservationScanError<E>> {
        let flow = self
            .bound
            .visit_initial(meter, |state| Ok(observe_result(observe(state))))
            .map_err(|error| ObservationScanError::Model(grounded_evaluation(error)))?;
        scan_result(flow)
    }

    /// Scan one grounded call without evaluating unrelated actions.
    pub fn scan_grounded<E>(
        &self,
        state: &State,
        call: &GroundedUpdate,
        meter: &Meter,
        mut observe: impl FnMut(State) -> Result<(), E>,
    ) -> Result<(), ObservationScanError<E>> {
        self.validate_grounded_call(state, call, meter)
            .map_err(ObservationScanError::Model)?;
        let flow = self
            .bound
            .visit_targets(call.action, state, &call.bindings, meter, |target| {
                Ok(observe_result(observe(target)))
            })
            .map_err(|error| ObservationScanError::Model(grounded_evaluation(error)))?;
        scan_result(flow)
    }

    fn validate_grounded_call(
        &self,
        state: &State,
        call: &GroundedUpdate,
        meter: &Meter,
    ) -> Result<(), GroundedStepError> {
        self.validate_state(state, meter)
            .map_err(GroundedStepError::Evaluation)?;
        if !self
            .bound
            .template
            .accepts_call(call, meter)
            .map_err(grounded_evaluation)?
        {
            return Err(GroundedStepError::InvalidCall);
        }
        Ok(())
    }

    /// Confirm a chosen destination against the original action predicate.
    pub fn allows(&self, source: &State, edge: &Edge, meter: &Meter) -> Result<bool, ReplayError> {
        Ok(self.bound.allows_metered(source, edge, Some(meter))?)
    }

    fn validate_state(&self, state: &State, meter: &Meter) -> Result<(), ReplayError> {
        if !super::replay::typed(&self.bound.template.variables, state, Some(meter))? {
            return Err(ReplayError::BadInitial);
        }
        Ok(())
    }
}

// Session listing returns owned rows. Keep its storage bounded even for a large work allowance.
const LIST_LIMIT: usize = 4096;

fn collect_row<T>(rows: &mut Vec<T>, row: T) -> Result<(), Diagnostic> {
    if rows.len() == LIST_LIMIT {
        return Err(Diagnostic::Domain(crate::DomainError::MaterializationLimit));
    }
    rows.push(row);
    Ok(())
}

fn grounded_evaluation(error: Diagnostic) -> GroundedStepError {
    GroundedStepError::Evaluation(error.into())
}

fn observe_result<E>(observed: Result<(), E>) -> ControlFlow<E> {
    match observed {
        Ok(()) => ControlFlow::Continue(()),
        Err(error) => ControlFlow::Break(error),
    }
}

fn scan_result<E>(flow: ControlFlow<E>) -> Result<(), ObservationScanError<E>> {
    match flow {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(error) => Err(ObservationScanError::Observer(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Sort, search::Template};

    #[test]
    fn additional_state_query_distinguishes_type_error_from_cutoff() {
        let truth = Expr::Literal(Sort::Bool, Value::Bool(true));
        let valid = Query::Invariant(truth.clone());
        let invalid = Query::Invariant(Expr::Literal(Sort::Nat, Value::Nat(1)));
        let template = Template {
            constants: vec![],
            variables: vec![],
            facts: vec![],
            init: truth,
            actions: vec![],
        }
        .check()
        .unwrap();
        let meter = Meter::new(Some(1_000));
        let execution = template.pinned_execution(&valid, &[], &meter).unwrap();
        let empty = State::new();
        assert!(matches!(
            execution.evaluate_state_query(&invalid, &empty, &meter),
            Err(ReplayError::InvalidQuery(_))
        ));
        assert_eq!(
            execution.evaluate_state_query(&valid, &empty, &Meter::new(Some(0))),
            Err(ReplayError::Cutoff)
        );
        assert_eq!(
            execution.evaluate_state_query(&valid, &empty, &meter),
            Ok(true)
        );
    }
}
