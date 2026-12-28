use super::{Context, Diagnostic, Expr, Value};

impl Expr {
    pub(super) fn observe_condition(
        &self,
        site: usize,
        cx: &mut Context<'_, Value>,
    ) -> Result<Value, Diagnostic> {
        let value = self.predicate(cx)?;
        if let Some(meter) = cx.meter {
            meter.enter_branch(site, u8::from(value));
        }
        Ok(Value::Bool(value))
    }

    /// Enter the marked arms before dispatch, including borrowed reads that
    /// do not call `eval` on their operand.
    pub(super) fn enter_observed_branches(&self, cx: &Context<'_, Value>) -> &Self {
        let mut expression = self;
        while let Self::ObserveBranch(site, arm, inner) = expression {
            if let Some(meter) = cx.meter {
                meter.enter_branch(*site, *arm);
            }
            expression = inner;
        }
        expression
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Meter, Read, Sort};

    fn evaluate(expr: &Expr, limit: u64) -> (Result<Value, Diagnostic>, u64) {
        let meter = Meter::new(Some(limit));
        let mut context = Context {
            constants: &[],
            current: super::super::Current::Slice(&[]),
            next: &[],
            bindings: Vec::new(),
            scope: Default::default(),
            meter: Some(&meter),
            typing: None,
            runtime: Default::default(),
            storage: None,
        };
        (expr.eval(&mut context), meter.observed_branches(0))
    }

    #[test]
    fn condition_evidence_requires_a_completed_boolean() {
        let literal = |value| Expr::Literal(Sort::Bool, Value::Bool(value));
        let condition = |expr| Expr::ObserveCondition(0, Box::new(expr));
        let active = condition(literal(true));
        assert_eq!(evaluate(&active, 0), (Err(Diagnostic::WorkLimit), 0));
        assert_eq!(evaluate(&active, 1), (Err(Diagnostic::WorkLimit), 0));
        assert_eq!(evaluate(&active, 2), (Ok(Value::Bool(true)), 0b10));
        let skipped = Expr::Or(vec![literal(true), active]);
        assert_eq!(evaluate(&skipped, 3), (Ok(Value::Bool(true)), 0));
        let invalid = condition(Expr::Read(Read::Current(0)));
        assert_eq!(evaluate(&invalid, 1), (Err(Diagnostic::InvalidRead), 0));
    }

    #[test]
    fn validation_requires_a_boolean_condition() {
        let expr = Expr::ObserveCondition(0, Box::new(Expr::Read(Read::Current(0))));
        let sorts = [Sort::Nat];
        let mut context = Context {
            constants: &[],
            current: super::super::Current::Slice(&sorts),
            next: &[],
            bindings: Vec::new(),
            scope: Default::default(),
            meter: None,
            typing: None,
            runtime: Default::default(),
            storage: None,
        };
        assert_eq!(expr.sort(&mut context), Err(Diagnostic::TypeMismatch));
    }

    #[test]
    fn contains_enters_the_collection_only_after_evaluating_the_member() {
        for input in [
            Value::Set([Value::Bool(true)].into()),
            Value::Seq(vec![Value::Bool(true)]),
        ] {
            let state = [input, Value::Bool(true)];
            let collection = Expr::Read(Read::Current(0));
            let member = Expr::Read(Read::Current(1));
            for limit in [Some(1), Some(3), None] {
                let evaluate = |collection| {
                    let meter = Meter::new(limit);
                    let mut context = Context {
                        constants: &[],
                        current: super::super::Current::Slice(&state),
                        next: &[],
                        bindings: Vec::new(),
                        scope: Default::default(),
                        meter: Some(&meter),
                        typing: None,
                        runtime: Default::default(),
                        storage: None,
                    };
                    let expr = Expr::Contains(Box::new(collection), Box::new(member.clone()));
                    (
                        expr.eval(&mut context),
                        meter.work(),
                        meter.observed_branches(0),
                    )
                };
                let (expected, work, _) = evaluate(collection.clone());
                let (observed, measured_work, entered) =
                    evaluate(Expr::ObserveBranch(0, 0, Box::new(collection.clone())));
                assert_eq!(observed, expected);
                assert_eq!(measured_work, work);
                assert_eq!(
                    observed,
                    limit.map_or(Ok(Value::Bool(true)), |_| Err(Diagnostic::WorkLimit)),
                );
                assert_eq!(entered, u64::from(limit != Some(1)));
            }
        }
    }
}
