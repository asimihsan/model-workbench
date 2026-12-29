//! Observe a verified path without supplying or filtering model transitions.

mod ordered;
pub use ordered::{
    ACTION_HISTORY_STAGE_LIMIT, ActionHistoryFinding, ActionHistoryPattern, ActionHistoryReport,
    HistoryMembershipChange, HistoryStage, MembershipDirection,
};

use std::mem::size_of;

use crate::{State, Step};

use super::{SessionError, SessionInstance, SessionPrefix};

const MAX_HISTORY_BYTES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryStatus {
    Complete,
    StepLimit,
    HistorySizeLimit,
}

/// The observer may record an alarm without rejecting the transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryUpdate<H> {
    pub history: H,
    pub alarm: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryObservation<H> {
    pub status: HistoryStatus,
    /// Last observed history. Absent when the history type exceeds the size limit.
    pub history: Option<Box<H>>,
    /// One-based transition number of the first observed alarm.
    pub first_alarm: Option<usize>,
    pub observed_steps: usize,
    pub model_work: u64,
    /// Inline bytes in one history value. Does not count callback scratch space.
    pub history_bytes: usize,
}

impl SessionInstance<'_> {
    /// Verify the complete supplied path before observing any part of it.
    ///
    /// Observation starts from the verified initial valuation and visits each
    /// transition in order, including named self-loops. The callback receives
    /// the preceding history, source state and full grounded transition.
    /// Observation spends no model work. Its cost is reported in callback
    /// invocations: one initializer when history fits, plus `observed_steps`
    /// updates. The observer retains at most 256 bytes of inline history
    /// payload. Callback runtime, captured data and memory reachable through
    /// references in the history remain the caller's responsibility.
    pub fn observe_history<H: Copy>(
        &self,
        prefix: &SessionPrefix,
        model_work_limit: u64,
        observation_step_limit: usize,
        initial: impl FnOnce(&State) -> H,
        update: impl FnMut(H, &State, &Step) -> HistoryUpdate<H>,
    ) -> Result<HistoryObservation<H>, SessionError> {
        let model_work = self.verify_prefix(prefix, model_work_limit)?;
        let history_bytes = size_of::<H>();
        if history_bytes > MAX_HISTORY_BYTES {
            return Ok(HistoryObservation {
                status: HistoryStatus::HistorySizeLimit,
                history: None,
                first_alarm: None,
                observed_steps: 0,
                model_work,
                history_bytes,
            });
        }

        Ok(observe_checked_history(
            prefix,
            model_work,
            observation_step_limit,
            initial,
            update,
        ))
    }
}

// Keep the frame containing the generic history out of the size-rejection path.
#[inline(never)]
fn observe_checked_history<H: Copy>(
    prefix: &SessionPrefix,
    model_work: u64,
    observation_step_limit: usize,
    initial: impl FnOnce(&State) -> H,
    mut update: impl FnMut(H, &State, &Step) -> HistoryUpdate<H>,
) -> HistoryObservation<H> {
    let mut history = initial(&prefix.initial);
    let mut source = &prefix.initial;
    let mut first_alarm = None;
    let observed_steps = observation_step_limit.min(prefix.steps.len());
    for (index, checkpoint) in prefix.steps[..observed_steps].iter().enumerate() {
        let step = &checkpoint.transition;
        let observed = update(history, source, step);
        history = observed.history;
        if observed.alarm {
            first_alarm.get_or_insert(index + 1);
        }
        source = &step.destination;
    }
    HistoryObservation {
        status: if observed_steps == prefix.steps.len() {
            HistoryStatus::Complete
        } else {
            HistoryStatus::StepLimit
        },
        history: Some(Box::new(history)),
        first_alarm,
        observed_steps,
        model_work,
        history_bytes: size_of::<H>(),
    }
}
