//! Shared named transition evaluation for graph exploration and grounded execution.
use super::*;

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
            return self.visit_prefix_named(source, run, plan, visit);
        }
        let meter = run.meter;
        for (id, action) in self.template.actions.iter().enumerate() {
            #[cfg(feature = "behavioral-reduction-study")]
            let mut group = transition_census::TransitionCensus::begin(run, id);
            #[cfg(feature = "behavioral-reduction-study")]
            if let Some(group) = &group
                && transition_census::TransitionCensus::use_empty_hit(run, group)
            {
                continue;
            }
            #[cfg(feature = "behavioral-reduction-study")]
            if let Some(delta) = group
                .as_ref()
                .and_then(|group| transition_census::TransitionCensus::delta_hit(run, group))
            {
                if let ControlFlow::Break(found) =
                    self.visit_delta(id, source, run, &delta, &mut visit)?
                {
                    return Ok(ControlFlow::Break(found));
                }
                continue;
            }
            let result =
                visit_assignments(&self.template.parameter_widths[id], None, |ordinals, _| {
                    meter.charge()?;
                    let bindings = tuple(&action.parameters, ordinals, meter, &self.storage)?;
                    self.visit_targets(id, source, &bindings, meter, |target| {
                        run.stats.named_edges = run.stats.named_edges.saturating_add(1);
                        #[cfg(feature = "branch-observation-study")]
                        meter.observe_action(id, source, &target);
                        #[cfg(feature = "behavioral-reduction-study")]
                        let mut visit = |run: &mut Run<'_>, edge: Edge| {
                            let before = group.as_ref().map(|_| meter.work());
                            let pending = group.as_ref().and_then(|group| {
                                let capture = group.capture.as_ref()?;
                                let written = self.template.successor_writes[id].as_deref()?;
                                capture.before_edge(ordinals, written, &edge.target, meter.work())
                            });
                            let result = visit(run, edge);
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
                        visit(
                            run,
                            Edge {
                                action: id,
                                name: Arc::clone(&action.name),
                                bindings: bindings.clone(),
                                target,
                            },
                        )
                    })
                })?;
            match result.outcome {
                VisitOutcome::Stopped(found) => return Ok(ControlFlow::Break(found)),
                VisitOutcome::Exhausted =>
                {
                    #[cfg(feature = "behavioral-reduction-study")]
                    if let Some(group) = group {
                        transition_census::TransitionCensus::complete(run, group);
                    }
                }
                VisitOutcome::Cutoff => return Err(Diagnostic::WorkLimit),
            }
        }
        Ok(ControlFlow::Continue(()))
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
