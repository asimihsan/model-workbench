//! Recompute the selected prefix and one loop under a different assignment.

use std::{borrow::Cow, collections::BTreeMap};

enum ProjectedCall {
    Updated(State),
    Stutter,
    Blocked,
}

use super::{
    Bound, CheckedTemplate, FairLookup, FairnessKind, LassoAssessment, LassoStart, LoopSamples,
    ReplayError, State, TemporalQuery, fair_on_loop, typed,
};
use crate::{Diagnostic, GroundedUpdate, Meter, ScheduleFailure, ScheduleOutcome, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemporalCall {
    Named(GroundedUpdate),
    Stutter,
}

#[derive(Clone, Copy, Debug)]
pub struct LassoSchedule<'a> {
    pub start: LassoStart<'a>,
    pub calls: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TemporalScheduleObservations {
    pub path: Option<ScheduleOutcome>,
    pub completed: usize,
    pub trigger: Option<bool>,
    /// First satisfying state at or after the selected trigger index.
    pub first_response: Option<usize>,
    /// Present after the selected traversal reaches its final state.
    pub loop_closed: Option<bool>,
    /// Present only for a closed loop with fully evaluated fairness.
    pub fairness: Option<LassoAssessment>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TemporalScheduleReport<E> {
    pub observations: TemporalScheduleObservations,
    pub result: Result<(), ScheduleFailure<E>>,
}

impl CheckedTemplate {
    /// Project one finite prefix and loop without requiring a B failure.
    /// `call_at` must return the same decoded call when a loop index is
    /// revisited for fairness. It is never queried beyond a blocked call.
    pub fn project_pinned_lasso<E>(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        schedule: LassoSchedule<'_>,
        call_at: impl Fn(usize) -> Result<TemporalCall, E>,
        meter: &Meter,
        mut observe: impl FnMut(usize, &State) -> Result<(), E>,
    ) -> TemporalScheduleReport<E> {
        let mut observations = TemporalScheduleObservations::default();
        let result = (|| {
            self.static_part
                .validate_pin(constants, meter)
                .map_err(|error| {
                    if error == Diagnostic::InvalidPinnedConstants {
                        ReplayError::BadInstance
                    } else {
                        ReplayError::from(error)
                    }
                })?;
            self.check_temporal_metered(query, Some(meter))
                .map_err(|error| {
                    if error == Diagnostic::WorkLimit {
                        ReplayError::Cutoff
                    } else {
                        ReplayError::InvalidQuery(error)
                    }
                })?;
            let bound = self.bind(constants);
            if !bound.admissible_instance(meter)? {
                return Err(ReplayError::NoInstance.into());
            }
            let start = schedule.start;
            if !bound.admits_replay_initial(start.initial, meter)? {
                observations.path = Some(ScheduleOutcome::InitialRejected);
                return Ok(());
            }
            let response = query
                .responses
                .get(start.response)
                .ok_or(ReplayError::BadLasso)?;
            if start.trigger > start.loop_start
                || start.loop_start >= schedule.calls
                || !typed(&response.binders, start.bindings, Some(meter))?
            {
                return Err(ReplayError::BadLasso.into());
            }
            let mut state = Cow::Borrowed(start.initial);
            let mut loop_entry = None;
            for index in 0..=schedule.calls {
                let repeated_entry =
                    index == schedule.calls && loop_entry.as_ref() == Some(state.as_ref());
                let evaluate_trigger = index == start.trigger;
                let evaluate_response = index >= start.trigger
                    && observations.first_response.is_none()
                    && !repeated_entry;
                let mut trigger = observations.trigger;
                let mut response_here = false;
                if evaluate_trigger || evaluate_response {
                    let mut context = bound
                        .context(&state, &[], start.bindings, Some(meter))
                        .with_binding_sorts(&response.binders);
                    if evaluate_trigger {
                        trigger = Some(response.trigger.predicate(&mut context)?);
                    }
                    if evaluate_response {
                        response_here = response.response.predicate(&mut context)?;
                    }
                }
                observe(index, &state).map_err(ScheduleFailure::Observation)?;
                observations.trigger = trigger;
                if response_here {
                    observations.first_response = Some(index);
                }
                observations.completed = index;
                if index == start.loop_start {
                    loop_entry = Some(state.as_ref().clone());
                }
                if index == schedule.calls {
                    break;
                }
                let call = call_at(index).map_err(ScheduleFailure::Decode)?;
                match bound.project_temporal_call(&state, call, index, meter)? {
                    ProjectedCall::Updated(next) => state = Cow::Owned(next),
                    ProjectedCall::Stutter => {}
                    ProjectedCall::Blocked => {
                        observations.path = Some(ScheduleOutcome::Blocked { call: index + 1 });
                        return Ok(());
                    }
                }
            }
            observations.path = Some(ScheduleOutcome::Completed);
            let loop_entry = loop_entry.expect("validated loop index");
            let closed = &loop_entry == state.as_ref();
            observations.loop_closed = Some(closed);
            if closed {
                observations.fairness = Some(bound.assess_projected_loop(
                    query,
                    schedule,
                    &loop_entry,
                    &call_at,
                    meter,
                )?);
            }
            Ok(())
        })();
        TemporalScheduleReport {
            observations,
            result,
        }
    }
}

impl Bound<'_> {
    fn project_temporal_call<E>(
        &self,
        source: &State,
        call: TemporalCall,
        index: usize,
        meter: &Meter,
    ) -> Result<ProjectedCall, ScheduleFailure<E>> {
        match call {
            TemporalCall::Named(call) => self
                .project_update(source, call, index + 1, meter)
                .map(|next| next.map_or(ProjectedCall::Blocked, ProjectedCall::Updated)),
            TemporalCall::Stutter => {
                meter.charge()?;
                Ok(ProjectedCall::Stutter)
            }
        }
    }

    fn assess_projected_loop<E>(
        &self,
        query: &TemporalQuery,
        schedule: LassoSchedule<'_>,
        entry: &State,
        call_at: &impl Fn(usize) -> Result<TemporalCall, E>,
        meter: &Meter,
    ) -> Result<LassoAssessment, ScheduleFailure<E>> {
        let fairness = self.ground_fairness(query, meter)?;
        let lookup = FairLookup::build(&fairness, meter)?;
        let mut assessment = LassoAssessment::default();
        let start = schedule.start.loop_start;
        assessment.initialize(start, &fairness);
        assessment.loop_positions = schedule.calls - start;
        if fairness.is_empty() {
            return Ok(assessment);
        }
        let mut cache = BTreeMap::new();
        let mut samples = LoopSamples::default();
        let mut source = Cow::Borrowed(entry);
        for index in start..schedule.calls {
            let call = call_at(index).map_err(ScheduleFailure::Decode)?;
            let destination = self.project_temporal_call(&source, call, index, meter)?;
            let target = match &destination {
                ProjectedCall::Updated(target) => target,
                ProjectedCall::Stutter => source.as_ref(),
                ProjectedCall::Blocked => return Err(ReplayError::BadLasso.into()),
            };
            let successors = self.cached_loop_successors(&mut cache, &source, &lookup, meter)?;
            let occurrence = successors.occurrences.get_mut(target);
            samples.remember(&mut successors.sample_index, occurrence);
            let occurrence = successors.occurrences.get(target);
            for (rule, row) in assessment.rules.iter_mut().enumerate() {
                meter.charge()?;
                row.record(
                    index,
                    successors.enabled.contains(&rule),
                    occurrence.is_some_and(|entry| entry.rules.contains(&rule)),
                );
            }
            if let ProjectedCall::Updated(state) = destination {
                source = Cow::Owned(state);
            }
        }
        if source.as_ref() != entry {
            return Err(ReplayError::BadLasso.into());
        }
        for row in &mut assessment.rules {
            meter.charge()?;
            row.rejects = !fair_on_loop!(
                row.kind == FairnessKind::Strong,
                row.enabled_count != 0,
                row.enabled_count == assessment.loop_positions,
                row.satisfied_count != 0
            );
        }
        samples.finish(&mut assessment, &cache);
        Ok(assessment)
    }
}
