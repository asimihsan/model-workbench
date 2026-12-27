use super::{Context, Expr, Value};

impl Expr {
    /// Enter the marked arms before dispatch, including borrowed reads that
    /// do not call `eval` on their operand.
    pub(super) fn enter_observed_branches(&self, cx: &Context<'_, Value>) -> &Self {
        let mut expression = self;
        while let Self::ObserveBranch(arm, inner) = expression {
            if let Some(meter) = cx.meter {
                meter.enter_branch(*arm);
            }
            expression = inner;
        }
        expression
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Diagnostic, Meter, Read};

    #[test]
    fn contains_enters_the_collection_only_after_evaluating_the_member() {
        let state = [Value::Set([Value::Bool(true)].into()), Value::Bool(true)];
        let collection = Expr::Read(Read::Current(0));
        let member = Expr::Read(Read::Current(1));
        for limit in [Some(1), None] {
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
                    meter.observed_branches(),
                )
            };
            let (expected, work, _) = evaluate(collection.clone());
            let (observed, measured_work, entered) =
                evaluate(Expr::ObserveBranch(0, Box::new(collection.clone())));
            assert_eq!(observed, expected);
            assert_eq!(measured_work, work);
            if limit.is_some() {
                assert_eq!(observed, Err(Diagnostic::WorkLimit));
                assert_eq!(entered, 0);
            } else {
                assert_eq!(observed, Ok(Value::Bool(true)));
                assert_eq!(entered, 1);
            }
        }
    }
}
