//! Shared named transition evaluation for graph exploration and grounded execution.
use super::*;
#[cfg(feature = "behavioral-reduction-study")]
use super::{binding_prefix::ActionPrefix, transition_census::TransitionCensus};

impl Bound<'_> {
    pub(super) fn successor_row(
        &self,
        run: &mut Run<'_>,
        parent: usize,
        edge: &Edge,
    ) -> Result<Row, Diagnostic> {
        if let Some(writes) = &self.template.successor_writes[edge.action] {
            run.states.row_after_update(parent, &edge.target, writes)
        } else {
            run.states.row(&edge.target)
        }
    }

    pub(super) fn visit_named<B>(
        &self,
        source: &State,
        run: &mut Run<'_>,
        mut visit: impl FnMut(&mut Run<'_>, Edge) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let _phase = crate::observe::span(crate::observe::Phase::Successors);
        #[cfg(feature = "behavioral-reduction-study")]
        if let Some(plan) = run.prefix_plan {
            for action in plan.actions() {
                if let ControlFlow::Break(found) =
                    self.visit_action_group(action.id, source, run, Some(action), &mut visit)?
                {
                    return Ok(ControlFlow::Break(found));
                }
            }
            return Ok(ControlFlow::Continue(()));
        }

        for id in 0..self.template.actions.len() {
            if let ControlFlow::Break(found) = self.visit_action_group(
                id,
                source,
                run,
                #[cfg(feature = "behavioral-reduction-study")]
                None,
                &mut visit,
            )? {
                return Ok(ControlFlow::Break(found));
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn visit_action_group<B>(
        &self,
        id: usize,
        source: &State,
        run: &mut Run<'_>,
        #[cfg(feature = "behavioral-reduction-study")] planned: Option<&ActionPrefix<'_>>,
        visit: &mut impl FnMut(&mut Run<'_>, Edge) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        #[cfg(any(
            feature = "behavioral-reduction-study",
            feature = "branch-observation-study"
        ))]
        let meter = run.meter;
        let action = &self.template.actions[id];
        #[cfg(feature = "behavioral-reduction-study")]
        let mut group = if planned.is_some() {
            TransitionCensus::begin_indexed_empty(run, id)
        } else {
            TransitionCensus::begin(run, id)
        };
        #[cfg(feature = "behavioral-reduction-study")]
        if let Some(group) = &group {
            if TransitionCensus::use_empty_hit(run, group) {
                return Ok(ControlFlow::Continue(()));
            }
            if let Some(delta) = TransitionCensus::delta_hit(run, group) {
                return self.visit_delta(id, source, run, &delta, visit);
            }
        }

        let mut emit =
            |run: &mut Run<'_>, ordinals: &[usize], bindings: &[Value], target: State| {
                run.stats.named_edges = run.stats.named_edges.saturating_add(1);
                #[cfg(feature = "branch-observation-study")]
                {
                    #[cfg(feature = "behavioral-reduction-study")]
                    let observe = planned.is_none();
                    #[cfg(not(feature = "behavioral-reduction-study"))]
                    let observe = true;
                    if observe {
                        meter.observe_action(id, source, &target);
                    }
                }
                let edge = Edge {
                    action: id,
                    name: Arc::clone(&action.name),
                    bindings: bindings.to_vec(),
                    target,
                };
                #[cfg(not(feature = "behavioral-reduction-study"))]
                let _ = ordinals;
                #[cfg(feature = "behavioral-reduction-study")]
                let before = group
                    .as_ref()
                    .filter(|_| planned.is_none())
                    .map(|_| meter.work());
                #[cfg(feature = "behavioral-reduction-study")]
                let pending = group.as_mut().and_then(|group| {
                    let capture = group.capture.as_ref()?;
                    let written = self.template.successor_writes[id].as_deref()?;
                    if !capture.fits(ordinals.len(), written.len()) {
                        group.retention_blocked = true;
                        return None;
                    }
                    capture.before_edge(ordinals, written, &edge.target, meter.work())
                });
                let result = visit(run, edge);
                #[cfg(feature = "behavioral-reduction-study")]
                if let (Some(group), Some(before)) = (&mut group, before) {
                    group.callback_work += meter.work() - before;
                    if let Some(capture) = &mut group.capture
                        && pending
                            .and_then(|edge| capture.after_edge(edge, run))
                            .is_none()
                    {
                        group.capture = None;
                    }
                }
                result
            };

        #[cfg(feature = "behavioral-reduction-study")]
        let result = if let Some(planned) = planned {
            self.visit_prefix_group(source, run, planned, &mut emit)?
        } else {
            self.visit_cartesian_group(id, source, run, &mut emit)?
        };
        #[cfg(not(feature = "behavioral-reduction-study"))]
        let result = self.visit_cartesian_group(id, source, run, &mut emit)?;

        match result {
            VisitOutcome::Stopped(found) => Ok(ControlFlow::Break(found)),
            VisitOutcome::Exhausted => {
                #[cfg(feature = "behavioral-reduction-study")]
                if let Some(group) = group {
                    TransitionCensus::complete(run, group);
                }
                Ok(ControlFlow::Continue(()))
            }
            VisitOutcome::Cutoff => Err(Diagnostic::WorkLimit),
        }
    }

    fn visit_cartesian_group<B>(
        &self,
        id: usize,
        source: &State,
        run: &mut Run<'_>,
        emit: &mut impl FnMut(
            &mut Run<'_>,
            &[usize],
            &[Value],
            State,
        ) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<VisitOutcome<B>, Diagnostic> {
        let meter = run.meter;
        let action = &self.template.actions[id];
        let result =
            visit_assignments(&self.template.parameter_widths[id], None, |ordinals, _| {
                meter.charge()?;
                let bindings = tuple(&action.parameters, ordinals, meter, &self.storage)?;
                self.visit_targets(id, source, &bindings, meter, |target| {
                    emit(run, ordinals, &bindings, target)
                })
            })?;
        Ok(result.outcome)
    }

    pub(super) fn visit_targets<B>(
        &self,
        id: usize,
        source: &State,
        bindings: &[Value],
        meter: &Meter,
        mut visit: impl FnMut(State) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let action = &self.template.actions[id];
        match &action.step {
            Step::Update { guard, writes } => {
                if let Some(target) = self.update(
                    source,
                    bindings,
                    &action.parameters,
                    guard,
                    writes,
                    Some(meter),
                )? {
                    return visit(target);
                }
                Ok(ControlFlow::Continue(()))
            }
            Step::Relation(predicate) => {
                let holds = |target: &State| {
                    predicate.predicate(
                        &mut self
                            .context(source, target, bindings, Some(meter))
                            .with_binding_sorts(&action.parameters),
                    )
                };
                if let Some(plan) = self.template.execution.action(id) {
                    let target =
                        plan.evaluate(self, source, bindings, &action.parameters, meter)?;
                    if holds(&target)? {
                        return visit(target);
                    }
                    return Ok(ControlFlow::Continue(()));
                }
                let candidates = visit_assignments(&self.template.widths, None, |ordinals, _| {
                    meter.charge()?;
                    let target = tuple(&self.template.variables, ordinals, meter, &self.storage)?;
                    if holds(&target)? {
                        visit(target)
                    } else {
                        Ok(ControlFlow::Continue(()))
                    }
                })?;
                match candidates.outcome {
                    VisitOutcome::Stopped(found) => Ok(ControlFlow::Break(found)),
                    VisitOutcome::Exhausted => Ok(ControlFlow::Continue(())),
                    VisitOutcome::Cutoff => Err(Diagnostic::WorkLimit),
                }
            }
        }
    }
}
