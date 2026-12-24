//! Shared initialization for safety, reachability and the temporal graph.
use super::*;

impl Bound<'_> {
    pub(super) fn visit_initial<B>(
        &self,
        meter: &Meter,
        mut visit: impl FnMut(State) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let _phase = crate::observe::span(crate::observe::Phase::Initialization);
        if let Some(plan) = self.template.execution.initial() {
            let state = plan.evaluate(self, &[], &[], &[], meter)?;
            return if self.template.init.predicate(&mut self.context(
                &state,
                &[],
                &[],
                Some(meter),
            ))? {
                visit(state)
            } else {
                Ok(ControlFlow::Continue(()))
            };
        }
        let result = visit_assignments(&self.template.widths, None, |ordinals, _| {
            meter.charge()?;
            let state = tuple(&self.template.variables, ordinals, meter, &self.storage)?;
            if self
                .template
                .init
                .predicate(&mut self.context(&state, &[], &[], Some(meter)))?
            {
                visit(state)
            } else {
                Ok(ControlFlow::Continue(()))
            }
        })?;
        match result.outcome {
            VisitOutcome::Stopped(found) => Ok(ControlFlow::Break(found)),
            VisitOutcome::Exhausted => Ok(ControlFlow::Continue(())),
            VisitOutcome::Cutoff => Err(Diagnostic::WorkLimit),
        }
    }
}
