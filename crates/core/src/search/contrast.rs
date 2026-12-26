//! Projection of a fixed sequence of named guarded updates.

use std::borrow::Cow;

use super::{
    Bound, CheckedTemplate, GroundedUpdate, Query, ReplayError, State, Step, replay::typed,
};
use crate::{Diagnostic, Meter, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleOutcome {
    Completed,
    InitialRejected,
    /// One-based call index. The source state is at index `call - 1`.
    Blocked {
        call: usize,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum ScheduleFailure<E> {
    Decode(E),
    Validation(ReplayError),
    InvalidCall { call: usize },
    UnsupportedRelation { call: usize },
}

impl<E> From<ReplayError> for ScheduleFailure<E> {
    fn from(error: ReplayError) -> Self {
        Self::Validation(error)
    }
}

impl<E> From<Diagnostic> for ScheduleFailure<E> {
    fn from(error: Diagnostic) -> Self {
        ReplayError::from(error).into()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ScheduleReport<E> {
    pub outcome: Result<ScheduleOutcome, ScheduleFailure<E>>,
    /// Calls whose destinations and invariant evaluations are both complete.
    pub completed: usize,
    /// Zero-based index of the first tested state at which the invariant fails.
    pub first_false: Option<usize>,
    /// Truth of the invariant at the last fully tested state.
    pub final_truth: Option<bool>,
}

impl CheckedTemplate {
    /// Recompute one grounded schedule under this template and assignment.
    /// The observer receives state zero and each fully evaluated destination.
    /// A named no-op advances the call index. A blocked call and its suffix
    /// produce no state. An error retains the previously observed prefix.
    pub fn project_pinned_schedule<E>(
        &self,
        query: &Query,
        constants: &[Value],
        initial: &State,
        calls: impl IntoIterator<Item = Result<GroundedUpdate, E>>,
        meter: &Meter,
        mut observe: impl FnMut(usize, &State, bool),
    ) -> ScheduleReport<E> {
        let mut completed = 0;
        let mut first_false = None;
        let mut final_truth = None;
        let outcome = (|| {
            let Query::Invariant(predicate) = query else {
                return Err(ReplayError::InvalidQuery(Diagnostic::InvalidLiteral).into());
            };
            self.static_part
                .validate_pin(constants, meter)
                .map_err(|error| {
                    if error == Diagnostic::InvalidPinnedConstants {
                        ReplayError::BadInstance
                    } else {
                        ReplayError::from(error)
                    }
                })?;
            let bound = self.bind(constants);
            bound.check_replay_instance(query, meter)?;
            if !bound.admits_replay_initial(initial, meter)? {
                return Ok(ScheduleOutcome::InitialRejected);
            }
            let mut record = |index, state: &State| -> Result<(), Diagnostic> {
                let truth =
                    predicate.predicate(&mut bound.context(state, &[], &[], Some(meter)))?;
                if !truth {
                    first_false.get_or_insert(index);
                }
                final_truth = Some(truth);
                observe(index, state, truth);
                Ok(())
            };
            record(0, initial)?;
            let mut state = Cow::Borrowed(initial);
            for (index, next) in calls.into_iter().enumerate() {
                let call = index + 1;
                let next = next.map_err(ScheduleFailure::Decode)?;
                let Some(target) = bound.project_update(&state, next, call, meter)? else {
                    return Ok(ScheduleOutcome::Blocked { call });
                };
                record(call, &target)?;
                completed = call;
                state = Cow::Owned(target);
            }
            Ok(ScheduleOutcome::Completed)
        })();
        ScheduleReport {
            outcome,
            completed,
            first_false,
            final_truth,
        }
    }
}

impl Bound<'_> {
    fn project_update<E>(
        &self,
        source: &State,
        call: GroundedUpdate,
        index: usize,
        meter: &Meter,
    ) -> Result<Option<State>, ScheduleFailure<E>> {
        meter.charge()?;
        let invalid = || ScheduleFailure::InvalidCall { call: index };
        let action = self.template.actions.get(call.action).ok_or_else(invalid)?;
        if !typed(&action.parameters, &call.bindings, Some(meter))? {
            return Err(invalid());
        }
        let Step::Update { guard, writes } = &action.step else {
            return Err(ScheduleFailure::UnsupportedRelation { call: index });
        };
        self.update(
            source,
            &call.bindings,
            &action.parameters,
            guard,
            writes,
            Some(meter),
        )
        .map_err(ScheduleFailure::from)
    }
}
