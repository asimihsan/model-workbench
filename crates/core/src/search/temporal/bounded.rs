//! Bounded fair lasso enumeration for one unquantified response.
use std::{convert::Infallible, ops::ControlFlow};

use super::{
    CheckedTemplate, LassoStart, Meter, PinnedResponse, Run, State, TemporalQuery, TemporalStep,
    Value,
};
use crate::{
    Diagnostic,
    search::{ReplayError, ReplayFailure, StateChoice},
};

pub const MAX_BOUNDED_LASSO_STEPS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundedLassoLimits {
    pub prefix_steps: usize,
    pub loop_steps: usize,
    /// Logical nodes retained in one witness path including grounded arguments.
    pub path_values: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundedLassoError {
    Unsupported,
    InitialState,
    Retention,
    Replay(ReplayError),
}

impl From<ReplayError> for BoundedLassoError {
    fn from(error: ReplayError) -> Self {
        Self::Replay(error)
    }
}

impl From<Diagnostic> for BoundedLassoError {
    fn from(error: Diagnostic) -> Self {
        ReplayError::from(error).into()
    }
}

impl CheckedTemplate {
    /// Visit verified fair lassos in increasing length and named action order.
    /// Supports one initial state, guarded updates and one unquantified response.
    pub fn visit_bounded_lassos<B>(
        &self,
        query: &TemporalQuery,
        constants: &[Value],
        limits: BoundedLassoLimits,
        meter: &Meter,
        mut visit: impl FnMut(LassoStart<'_>, &[TemporalStep]) -> ControlFlow<B>,
    ) -> Result<ControlFlow<B>, BoundedLassoError> {
        let [response] = query.responses.as_slice() else {
            return Err(BoundedLassoError::Unsupported);
        };
        let depth_limit = limits.prefix_steps.saturating_add(limits.loop_steps);
        if !response.binders.is_empty()
            || !self.only_guarded_updates()
            || limits.loop_steps == 0
            || depth_limit > MAX_BOUNDED_LASSO_STEPS
        {
            return Err(BoundedLassoError::Unsupported);
        }
        let pinned = self.pinned_response(query, constants, &[], meter)?;
        pinned.bound.ground_fairness(query, meter)?;
        self.execution.charge(meter)?;
        let mut initial = StateChoice::None;
        let _ = pinned.bound.visit_initial(meter, |state| {
            if matches!(initial, StateChoice::None) {
                initial = StateChoice::Unique(state);
                Ok(ControlFlow::Continue(()))
            } else {
                initial = StateChoice::Ambiguous;
                Ok(ControlFlow::Break(()))
            }
        })?;
        let StateChoice::Unique(initial) = initial else {
            return Err(BoundedLassoError::InitialState);
        };
        let used = weight(initial.iter(), limits.path_values, meter)?;
        let (triggered, discharged) = pinned.observe(&initial, false, meter)?;
        let outstanding = triggered && !discharged;
        let mut search = Search {
            pinned: &pinned,
            query,
            constants,
            limits,
            meter,
            initial,
            used,
            steps: Vec::new(),
            triggers: vec![outstanding],
        };
        let mut run = Run::new(meter);
        for length in 1..=depth_limit {
            if let ControlFlow::Break(found) = search.walk(
                length,
                outstanding,
                usize::from(discharged),
                &mut run,
                &mut visit,
            )? {
                return Ok(ControlFlow::Break(found));
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

struct Search<'a, 'model> {
    pinned: &'a PinnedResponse<'model>,
    query: &'a TemporalQuery,
    constants: &'a [Value],
    limits: BoundedLassoLimits,
    meter: &'a Meter,
    initial: State,
    steps: Vec<TemporalStep>,
    triggers: Vec<bool>,
    used: usize,
}

impl Search<'_, '_> {
    fn walk<B>(
        &mut self,
        remaining: usize,
        outstanding: bool,
        first_pending: usize,
        run: &mut Run<'_>,
        visit: &mut impl FnMut(LassoStart<'_>, &[TemporalStep]) -> ControlFlow<B>,
    ) -> Result<ControlFlow<B>, BoundedLassoError> {
        if remaining == 0 {
            return if outstanding {
                self.visit_closed(first_pending, visit)
            } else {
                Ok(ControlFlow::Continue(()))
            };
        }
        let source = self.state(self.steps.len()).clone();
        let bound = &self.pinned.bound;
        if let ControlFlow::Break(result) = bound.visit_named(&source, run, |run, edge| {
            let result = self.advance(
                TemporalStep::Named(edge),
                remaining,
                outstanding,
                first_pending,
                run,
                visit,
            );
            Ok(match result {
                Ok(ControlFlow::Continue(())) => ControlFlow::Continue(()),
                stop => ControlFlow::Break(stop),
            })
        })? {
            return result;
        }
        self.advance(
            TemporalStep::Stutter(source),
            remaining,
            outstanding,
            first_pending,
            run,
            visit,
        )
    }

    fn advance<B>(
        &mut self,
        step: TemporalStep,
        remaining: usize,
        outstanding: bool,
        first_pending: usize,
        run: &mut Run<'_>,
        visit: &mut impl FnMut(LassoStart<'_>, &[TemporalStep]) -> ControlFlow<B>,
    ) -> Result<ControlFlow<B>, BoundedLassoError> {
        self.meter.charge()?;
        let arguments = match &step {
            TemporalStep::Named(edge) => edge.bindings.as_slice(),
            TemporalStep::Stutter(_) => &[],
        };
        let new_weight = weight(
            target(&step).iter().chain(arguments),
            self.limits.path_values - self.used,
            self.meter,
        )?;
        let (trigger, discharged) = self
            .pinned
            .observe(target(&step), outstanding, self.meter)?;
        self.used += new_weight;
        self.steps.push(step);
        self.triggers.push(trigger && !discharged);
        let first_pending = if discharged {
            self.steps.len() + 1
        } else {
            first_pending
        };
        let result = self.walk(
            remaining - 1,
            (outstanding || trigger) && !discharged,
            first_pending,
            run,
            visit,
        );
        self.triggers.pop();
        self.steps.pop();
        self.used -= new_weight;
        result
    }

    fn visit_closed<B>(
        &self,
        first_pending: usize,
        visit: &mut impl FnMut(LassoStart<'_>, &[TemporalStep]) -> ControlFlow<B>,
    ) -> Result<ControlFlow<B>, BoundedLassoError> {
        let length = self.steps.len();
        let end = self.state(length);
        let lower = length
            .saturating_sub(self.limits.loop_steps)
            .max(first_pending);
        let upper = self.limits.prefix_steps.min(length - 1);
        let equality_cost = weight(end.iter(), usize::MAX, self.meter)? as u64;
        for loop_start in lower..=upper {
            if !self.meter.try_charge(equality_cost.saturating_add(1)) {
                return Err(Diagnostic::WorkLimit.into());
            }
            if self.state(loop_start) != end {
                continue;
            }
            for trigger in first_pending..=loop_start {
                self.meter.charge()?;
                if !self.triggers[trigger] {
                    continue;
                }
                let start = LassoStart {
                    initial: &self.initial,
                    loop_start,
                    trigger,
                    response: 0,
                    bindings: &[],
                };
                let fairness = self
                    .pinned
                    .bound
                    .template
                    .assess_pinned_lasso(
                        self.query,
                        self.constants,
                        start,
                        self.steps.iter().map(Ok::<_, Infallible>),
                        self.meter,
                    )
                    .map_err(|failure| match failure {
                        ReplayFailure::Validation(error) => error,
                        ReplayFailure::Decode(impossible) => match impossible {},
                    })?;
                if fairness.rules.iter().all(|rule| !rule.rejects)
                    && let ControlFlow::Break(found) = visit(start, &self.steps)
                {
                    return Ok(ControlFlow::Break(found));
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn state(&self, index: usize) -> &State {
        if index == 0 {
            &self.initial
        } else {
            target(&self.steps[index - 1])
        }
    }
}

fn target(step: &TemporalStep) -> &State {
    match step {
        TemporalStep::Named(edge) => &edge.target,
        TemporalStep::Stutter(state) => state,
    }
}

fn weight<'a>(
    values: impl Iterator<Item = &'a Value>,
    limit: usize,
    meter: &Meter,
) -> Result<usize, BoundedLassoError> {
    let mut total = 0;
    for value in values {
        let mut nodes = 0;
        value.account_nodes(&mut nodes, Some(meter))?;
        if nodes > limit - total {
            return Err(BoundedLassoError::Retention);
        }
        total += nodes;
    }
    Ok(total)
}
