use super::*;
use crate::{Diagnostic, Meter, Read};
use proptest::prelude::*;

fn map_sort() -> Sort {
    Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Bool))
}
fn tree() -> Value {
    Value::Map(
        [
            (Value::Bool(false), Value::Bool(false)),
            (Value::Bool(true), Value::Bool(true)),
        ]
        .into(),
    )
}
fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}
#[test]
fn production_nonliteral_forwarding_avoids_registry_borrows_for_every_value_shape() {
    let storage = StorageContext::new(StorageMode::Auto);
    let expression = Expr::Read(Read::Constant(0));
    let cx = Context {
        constants: &[],
        current: crate::expression::Current::Slice(&[]),
        next: &[],
        bindings: vec![],
        scope: Default::default(),
        meter: None,
        typing: None,
        storage: Some(&storage),
        runtime: storage.runtime_types(&[], &[], &[]),
    };
    let dense = StorageContext::candidate(StorageMode::Auto).pack(tree(), &map_sort());
    assert!(dense.is_dense());
    let values = [
        Value::Bool(true),
        tree(),
        dense.clone(),
        Value::Set([Value::Bool(true)].into()),
        Value::Record(vec![dense.clone()]),
        Value::Seq(vec![dense]),
    ];
    for value in &values {
        assert_eq!(cx.normalize_collection(value.clone(), &expression), *value);
    }
    let _exclusive_registry_borrow = storage.layouts.as_ref().unwrap().borrow_mut();
    for value in values {
        assert_eq!(cx.normalize(value.clone(), &expression), value);
    }
}
proptest! {
    #![proptest_config(ProptestConfig { cases: 128, failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0xf04a_a4d0), ..ProptestConfig::default() })]
    #[test]
    fn forwarding_literals_and_mixed_invalid_values_preserve_all_modes_and_prefixes(
        kind in 0u8..7, mixed in any::<bool>(), choice in 0u8..7,
    ) {
        let dense = StorageContext::candidate(StorageMode::Auto).pack(tree(), &map_sort());
        prop_assert!(dense.is_dense());
        let base = if mixed {dense} else {tree()};
        let input = match kind {
            0 => base,
            1 => Value::Map([(Value::Bool(false), Value::Bool(true))].into()),
            2 => Value::Map([(Value::Atom("Other".into(), usize::MAX), Value::Bool(false))].into()),
            3 => Value::Bool(false),
            4 => Value::Set([base].into()),
            5 => Value::Record(vec![base]),
            _ => Value::Seq(vec![base]),
        };
        let read = || Expr::Read(Read::Constant(0));
        let expression = match choice {
            0 => read(),
            1 => Expr::Call(vec![read()], Arc::new(Expr::Read(Read::Binding(0)))),
            2 => Expr::If(Box::new(boolean(true)), Box::new(read()), Box::new(Expr::Literal(map_sort(), tree()))),
            3 => Expr::Record(vec![read()]),
            4 => Expr::MakeSeq(map_sort(), 1, vec![read()]),
            5 => Expr::Put(Box::new(read()), Box::new(boolean(true)), Box::new(boolean(false))),
            _ => Expr::Literal(map_sort(), input.clone()),
        };
        let execute = |mode, candidate, limit| -> (Result<Value, Diagnostic>, u64) {
            let storage = if candidate {StorageContext::candidate(mode)} else {StorageContext::new(mode)};
            let meter = Meter::new(limit);
            let constants = [input.clone()];
            let sorts = [map_sort()];
            let mut cx = Context {
                constants: &constants, current: crate::expression::Current::Slice(&[]), next: &[], bindings: vec![], scope: Default::default(),
                meter: Some(&meter), typing: None, storage: Some(&storage), runtime: storage.runtime_types(&sorts, &[], &[]),
            };
            (expression.eval(&mut cx), meter.work())
        };
        let expected = execute(StorageMode::Generic, false, None);
        prop_assert!(expected.1 < 1000);
        for limit in std::iter::once(None).chain((0..=expected.1).map(Some)) {
            let expected = execute(StorageMode::Generic, false, limit);
            prop_assert_eq!(execute(StorageMode::Auto, false, limit), expected.clone());
            prop_assert_eq!(execute(StorageMode::Auto, true, limit), expected);
        }
    }
}
