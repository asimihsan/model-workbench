use super::*;
use crate::{Read, Sort, budget::Meter};

/// Previous eager implementation, retained as an independent operational baseline.
fn eager(map: &Expr, key: &Expr, cx: &mut Context<'_, Value>) -> Result<Value, Diagnostic> {
    cx.charge()?;
    let crate::ValueKind::Map(values) = map.eval(cx)?.into_kind() else {
        return Err(Diagnostic::TypeMismatch);
    };
    let result = values
        .get(&key.eval(cx)?)
        .cloned()
        .ok_or(Diagnostic::TypeMismatch)?;
    result.account_nodes(&mut 0, cx.meter)?;
    Ok(result)
}

#[test]
fn borrowed_lookup_preserves_eager_errors_work_and_every_cutoff() {
    let valid = Value::Map(BTreeMap::from([
        (Value::Bool(false), Value::Seq(vec![Value::Bool(true); 3])),
        (Value::Bool(true), Value::Seq(vec![Value::Bool(false); 2])),
    ]));
    let oversized = Value::Map(BTreeMap::from([(
        Value::Bool(false),
        Value::Seq(vec![Value::Bool(true); crate::domain::MAX_VALUE_NODES]),
    )]));
    for value in [valid, Value::Bool(false), oversized] {
        for read in [
            Read::Constant(0),
            Read::Current(0),
            Read::Next(0),
            Read::Binding(0),
            Read::Current(1),
        ] {
            for key in [
                Expr::Literal(Sort::Bool, Value::Bool(false)),
                Expr::Literal(Sort::Nat, Value::Nat(7)),
                Expr::Read(Read::Current(1)),
            ] {
                let map = Expr::Read(read);
                let expression = Expr::Get(Box::new(map.clone()), Box::new(key.clone()));
                for limit in (0..40).map(Some).chain([None]) {
                    let run = |optimized: bool| {
                        let meter = Meter::new(limit);
                        let slots = [value.clone()];
                        let mut cx = Context {
                            constants: &slots,
                            current: crate::expression::Current::Slice(&slots),
                            next: &slots,
                            bindings: slots.to_vec(),
                            scope: BTreeMap::new(),
                            meter: Some(&meter),
                            typing: None,
                            runtime: Default::default(),
                            storage: None,
                        };
                        let result = if optimized {
                            expression.eval(&mut cx)
                        } else {
                            eager(&map, &key, &mut cx)
                        };
                        (result, meter.work())
                    };
                    assert_eq!(run(true), run(false), "{read:?}, {key:?}, {limit:?}");
                }
            }
        }
    }
}
