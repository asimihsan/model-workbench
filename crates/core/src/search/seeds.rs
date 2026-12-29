//! Shared initialization for safety, reachability and the temporal graph.
use super::*;

enum SeedField<'a> {
    Fixed(&'a Expr),
    Choice(Vec<Value>),
}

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
        use execution::{Candidates, InitialField};

        let result = match self.template.execution.initial() {
            Some(Candidates::Unique(plan)) => {
                return admit(plan.evaluate(self, &[], &[], &[], meter)?);
            }
            Some(Candidates::Choices(fields)) => {
                let mut cx = self.context(&[], &[], &[], Some(meter));
                let mut prepared = Vec::with_capacity(fields.len());
                for field in fields {
                    match field {
                        InitialField::Fixed(rhs) => prepared.push(SeedField::Fixed(rhs)),
                        InitialField::Choice(set) => {
                            let value = set.eval(&mut cx)?;
                            let crate::ValueRef::Set(items) = value.kind() else {
                                return Err(Diagnostic::TypeMismatch);
                            };
                            if items.is_empty() {
                                return Ok(ControlFlow::Continue(()));
                            }
                            prepared.push(SeedField::Choice(items.iter().cloned().collect()));
                        }
                    }
                }
                // Variable order, with Bool and atom sets in their finite domain
                // order, preserves the order of admissible states and witnesses.
                let widths: Vec<_> = prepared
                    .iter()
                    .map(|field| match field {
                        SeedField::Fixed(_) => 1,
                        SeedField::Choice(items) => items.len(),
                    })
                    .collect();
                visit_assignments(&widths, None, |ordinals, _| {
                    meter.charge()?;
                    let state = prepared
                        .iter()
                        .zip(ordinals)
                        .map(|(field, &ordinal)| match field {
                            SeedField::Fixed(rhs) => rhs.eval(&mut cx),
                            SeedField::Choice(items) => Ok(items[ordinal].clone()),
                        })
                        .collect::<Result<State, Diagnostic>>()?;
                    admit(state)
                })?
            }
            None => visit_assignments(&self.template.widths, None, |ordinals, _| {
                meter.charge()?;
                admit(tuple(
                    &self.template.variables,
                    ordinals,
                    meter,
                    &self.storage,
                )?)
            })?,
        };
        match result.outcome {
            VisitOutcome::Stopped(found) => Ok(ControlFlow::Break(found)),
            VisitOutcome::Exhausted => Ok(ControlFlow::Continue(())),
            VisitOutcome::Cutoff => Err(Diagnostic::WorkLimit),
        }
    }
}
