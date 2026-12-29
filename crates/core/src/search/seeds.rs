//! Shared initialization for safety, reachability and the temporal graph.
use super::*;

impl Bound<'_> {
    pub(super) fn visit_initial<B>(
        &self,
        meter: &Meter,
        mut visit: impl FnMut(State) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let _phase = crate::observe::span(crate::observe::Phase::Initialization);
        let mut admit = |state: State| {
            if self
                .template
                .init
                .predicate(&mut self.context(&state, &[], &[], Some(meter)))?
            {
                visit(state)
            } else {
                Ok(ControlFlow::Continue(()))
            }
        };
        match self.template.execution.initial() {
            Some(execution::Candidates::Unique(plan)) => {
                return admit(plan.evaluate(self, &[], &[], &[], meter)?);
            }
            Some(execution::Candidates::Choice { set, writes }) => {
                let mut cx = self.context(&[], &[], &[], Some(meter));
                let choices = set.eval(&mut cx)?;
                let crate::ValueRef::Set(items) = choices.kind() else {
                    return Err(Diagnostic::TypeMismatch);
                };
                // Bool and atom set order agrees with finite-domain order.
                // All other fields are fixed, so this preserves the first witness.
                for item in items.iter() {
                    meter.charge()?;
                    let state = writes
                        .iter()
                        .map(|write| match write {
                            Some(rhs) => rhs.eval(&mut cx),
                            None => Ok(item.clone()),
                        })
                        .collect::<Result<State, Diagnostic>>()?;
                    if let ControlFlow::Break(found) = admit(state)? {
                        return Ok(ControlFlow::Break(found));
                    }
                }
                return Ok(ControlFlow::Continue(()));
            }
            None => {}
        }
        let result = visit_assignments(&self.template.widths, None, |ordinals, _| {
            meter.charge()?;
            admit(tuple(
                &self.template.variables,
                ordinals,
                meter,
                &self.storage,
            )?)
        })?;
        match result.outcome {
            VisitOutcome::Stopped(found) => Ok(ControlFlow::Break(found)),
            VisitOutcome::Exhausted => Ok(ControlFlow::Continue(())),
            VisitOutcome::Cutoff => Err(Diagnostic::WorkLimit),
        }
    }
}
