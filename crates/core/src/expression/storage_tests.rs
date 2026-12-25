use super::*;
use crate::{Diagnostic, Meter, Read};
use std::sync::Arc;
fn atom() -> Sort {
    Sort::Atom {
        name: "Key".into(),
        size: 3,
    }
}
fn literal(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}
fn evaluate(
    expr: &Expr,
    mode: StorageMode,
    limit: Option<u64>,
) -> (Result<Value, Diagnostic>, u64) {
    evaluate_in(expr, StorageContext::new(mode), limit)
}
fn evaluate_in(
    expr: &Expr,
    storage: StorageContext,
    limit: Option<u64>,
) -> (Result<Value, Diagnostic>, u64) {
    let meter = Meter::new(limit);
    let mut cx = Context {
        constants: &[],
        current: crate::expression::Current::Slice(&[]),
        next: &[],
        bindings: vec![],
        scope: Default::default(),
        meter: Some(&meter),
        typing: None,
        storage: Some(&storage),
        runtime: storage.runtime_types(&[], &[], &[]),
    };
    (expr.eval(&mut cx), meter.work())
}
#[test]
fn constructors_keep_declared_universes_through_calls_and_collection_binders() {
    let key = atom();
    let map = Expr::Tabulate(key.clone(), Box::new(literal(false)));
    let universe = Expr::MakeSet(
        key.clone(),
        vec![Expr::Literal(key.clone(), Value::Atom("Key".into(), 0))],
    );
    // The body is shared and its argument frame must replace, then restore,
    // the caller's set-element binding frame.
    let body = Arc::new(Expr::Tabulate(
        key.clone(),
        Box::new(Expr::Read(Read::Binding(0))),
    ));
    let mapped = Expr::MapEach(
        Box::new(universe),
        Box::new(Expr::Call(vec![literal(true)], body)),
    );
    let empty = Expr::Filter(
        Box::new(Expr::MakeSet(key.clone(), vec![])),
        Box::new(literal(true)),
    );
    let inserted = Expr::Insert(
        Box::new(empty.clone()),
        Box::new(Expr::Literal(key.clone(), Value::Atom("Key".into(), 1))),
    );
    let updated = Expr::Put(
        Box::new(map.clone()),
        Box::new(Expr::Literal(key.clone(), Value::Atom("Key".into(), 1))),
        Box::new(literal(true)),
    );
    for expr in [map, mapped, inserted, updated] {
        let (auto, work) = evaluate(&expr, StorageMode::Auto, None);
        let (generic, generic_work) = evaluate(&expr, StorageMode::Generic, None);
        assert_eq!(auto, generic);
        assert_eq!(work, generic_work);
        let candidate = evaluate_in(&expr, StorageContext::candidate(StorageMode::Auto), None);
        assert_eq!(candidate, (generic.clone(), generic_work));
        assert!(
            candidate.0.as_ref().unwrap().is_dense(),
            "candidate: {expr:?}"
        );
        assert_eq!(
            auto.as_ref().unwrap().is_dense(),
            matches!(auto.as_ref().unwrap().kind(), crate::ValueRef::Map(_)),
            "production: {expr:?}"
        );
        assert!(!generic.as_ref().unwrap().is_dense());
        if matches!(expr, Expr::MapEach(..)) {
            let value = auto.as_ref().unwrap();
            let crate::ValueRef::Set(maps) = value.kind() else {
                panic!("mapped set");
            };
            assert!(
                maps.iter().all(Value::is_dense),
                "explicit map builders inside set binders stay dense"
            );
        }
        assert!(work < 1000);
        for limit in 0..=work {
            assert_eq!(
                evaluate_in(
                    &expr,
                    StorageContext::candidate(StorageMode::Auto),
                    Some(limit)
                ),
                evaluate(&expr, StorageMode::Generic, Some(limit))
            );
            assert_eq!(
                evaluate(&expr, StorageMode::Auto, Some(limit)),
                evaluate(&expr, StorageMode::Generic, Some(limit)),
                "{expr:?} at {limit}"
            );
        }
    }
    let (empty, _) = evaluate(&empty, StorageMode::Auto, None);
    assert!(
        !empty.unwrap().is_dense(),
        "empty sets stay allocation-free"
    );
}
#[test]
fn decoding_and_optional_preparation_exhaustion_preserve_every_logical_charge() {
    let storage = StorageContext::new(StorageMode::Auto);
    let sorts = [
        Sort::Map(
            Box::new(Sort::Set(Box::new(Sort::Bool))),
            Box::new(Sort::Bool),
        ),
        Sort::Record(vec![
            Sort::Set(Box::new(Sort::Bool)),
            Sort::Seq(Box::new(Sort::Bool), 2),
        ]),
    ];
    for sort in sorts {
        for ordinal in 0..sort.axis_width().unwrap() {
            let a = Meter::new(None);
            let g = Meter::new(None);
            let value = sort
                .decode_with_storage(ordinal, Some(&a), &storage)
                .unwrap();
            assert_eq!(value, sort.decode_generic(ordinal, Some(&g)).unwrap());
            assert_eq!(a.work(), g.work());
            for limit in 0..=g.work() {
                let a = Meter::new(Some(limit));
                let g = Meter::new(Some(limit));
                assert_eq!(
                    sort.decode_with_storage(ordinal, Some(&a), &storage),
                    sort.decode_generic(ordinal, Some(&g))
                );
                assert_eq!(a.work(), g.work());
            }
        }
    }
    let expression = Expr::MakeSet(Sort::Bool, vec![literal(true)]);
    let expected = evaluate(&expression, StorageMode::Generic, None);
    let storage = StorageContext::candidate(StorageMode::Auto);
    storage.metadata.as_ref().unwrap().retained_types.set(16384);
    let meter = Meter::new(None);
    let mut cx = Context {
        constants: &[],
        current: crate::expression::Current::Slice(&[]),
        next: &[],
        bindings: vec![],
        scope: Default::default(),
        meter: Some(&meter),
        typing: None,
        storage: Some(&storage),
        runtime: storage.runtime_types(&[], &[], &[]),
    };
    let result = expression.eval(&mut cx);
    assert_eq!((result.clone(), meter.work()), expected);
    assert!(
        !result.unwrap().is_dense(),
        "physical metadata exhaustion selects Generic"
    );
}

#[test]
fn shared_call_body_is_specialized_by_complete_declared_argument_frame() {
    let body = Arc::new(Expr::Read(Read::Binding(0)));
    let key = atom();
    let mut storage = StorageContext::candidate(StorageMode::Auto);
    // Same Arc body under incompatible collection sorts must not reuse the
    // first call's cached type or infer a universe from its members.
    let expressions = [
        Expr::Call(vec![Expr::MakeSet(key.clone(), vec![])], Arc::clone(&body)),
        Expr::Call(vec![Expr::MakeSet(Sort::Bool, vec![literal(true)])], body),
    ];
    for expression in expressions {
        let meter = Meter::new(None);
        let mut cx = Context {
            constants: &[],
            current: crate::expression::Current::Slice(&[]),
            next: &[],
            bindings: vec![],
            scope: Default::default(),
            meter: Some(&meter),
            typing: None,
            storage: Some(&storage),
            runtime: storage.runtime_types(&[], &[], &[]),
        };
        let value = expression.eval(&mut cx).unwrap();
        assert_eq!(
            Some(value.is_dense()),
            Some(!matches!(value.kind(), crate::ValueRef::Set(set) if set.is_empty()))
        );
    }
    // A Generic execution owns no layout registry at all.
    storage = StorageContext::new(StorageMode::Generic);
    assert!(storage.layouts.is_none());
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config {
        cases: 128, failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0xf04a_ded0),
        ..proptest::test_runner::Config::default()
    })]
    #[test]
    fn public_reads_and_forwarding_calls_keep_invalid_values_and_competing_errors(
        mask in 0u8..8, invalid_kind in 0u8..5, lookup in 0usize..4,
    ) {
        let keys = atom();
        let sort = Sort::Map(Box::new(keys.clone()), Box::new(Sort::Bool));
        let raw = match invalid_kind {
            0 | 1 => Value::Map((0..if invalid_kind == 0 {3} else {1}).map(|i|
                (Value::Atom("Key".into(), i), Value::Bool(mask & (1 << i) != 0))).collect()),
            2 => Value::Bool(true),
            3 => Value::Map([(Value::Atom("Foreign".into(), 0), Value::Bool(false))].into()),
            _ => Value::Map([(Value::Atom("Key".into(), usize::MAX), Value::Bool(true))].into()),
        };
        let physical = StorageContext::new(StorageMode::Auto).pack(raw.clone(), &sort);
        let body = Arc::new(Expr::If(Box::new(literal(true)), Box::new(Expr::Read(Read::Binding(0))),
            Box::new(Expr::Literal(sort.clone(), Value::Map((0..3).map(|i| (Value::Atom("Key".into(), i), Value::Bool(false))).collect())))));
        let forwarding = Expr::Call(vec![Expr::Read(Read::Constant(0))], body);
        let expressions = [forwarding.clone(), Expr::Get(Box::new(forwarding),
            Box::new(Expr::Literal(keys, Value::Atom("Key".into(), lookup))))];
        for input in [raw, physical] {
            for expression in &expressions {
                let execute = |mode, limit, candidate| {
                    let storage = if candidate { StorageContext::candidate(mode) } else { StorageContext::new(mode) };
                    let meter = Meter::new(limit);
                    let constants = [input.clone()];
                    let sorts = [sort.clone()];
                    let mut cx = Context {
                        constants: &constants, current: crate::expression::Current::Slice(&[]), next: &[], bindings: vec![], scope: Default::default(),
                        meter: Some(&meter), typing: None, storage: Some(&storage),
                        runtime: storage.runtime_types(&sorts, &[], &[]),
                    };
                    (expression.eval(&mut cx), meter.work())
                };
                let expected = execute(StorageMode::Generic, None, false);
                proptest::prop_assert_eq!(execute(StorageMode::Auto, None, false), expected.clone());
                proptest::prop_assert_eq!(execute(StorageMode::Auto, None, true), expected.clone());
                for budget in 0..=expected.1 {
                    proptest::prop_assert_eq!(execute(StorageMode::Auto, Some(budget), false), execute(StorageMode::Generic, Some(budget), false));
                    proptest::prop_assert_eq!(execute(StorageMode::Auto, Some(budget), true), execute(StorageMode::Generic, Some(budget), false));
                }
            }
        }
    }
}

#[test]
fn production_has_no_runtime_type_framework_and_candidate_shares_borrowed_frames() {
    let declared = [Sort::Map(Box::new(atom()), Box::new(Sort::Bool))];
    let generic = StorageContext::new(StorageMode::Generic);
    assert!(generic.runtime_types(&declared, &[], &[]).is_none());
    assert!(generic.metadata.is_none());
    let expression = Expr::All(
        atom(),
        Box::new(Expr::Call(
            vec![literal(true)],
            Arc::new(Expr::Read(Read::Binding(0))),
        )),
    );
    let _ = evaluate_in(&expression, generic, None);
    let production = StorageContext::new(StorageMode::Auto);
    assert!(production.metadata.is_none());
    assert!(production.runtime_types(&declared, &[], &[]).is_none());
    let auto = StorageContext::candidate(StorageMode::Auto);
    let constants = [Value::Bool(true)];
    let ground = [Sort::Bool];
    let mut cx = Context {
        constants: &constants,
        current: crate::expression::Current::Slice(&[]),
        next: &[],
        bindings: vec![Value::Bool(false)],
        scope: Default::default(),
        meter: None,
        typing: None,
        storage: Some(&auto),
        runtime: auto.runtime_types(&declared, &[], &[]),
    }
    .with_binding_sorts(&ground);
    assert!(matches!(
        cx.runtime.as_ref().unwrap().bindings,
        Cow::Borrowed(_)
    ));
    let read = Expr::Read(Read::Constant(0));
    let first = cx.result_sort(&read).unwrap();
    let retained = auto.metadata.as_ref().unwrap().retained_types.get();
    let second = cx.result_sort(&read).unwrap();
    assert!(
        Arc::ptr_eq(&first, &second),
        "cache hits share the complete boxed sort"
    );
    assert_eq!(
        retained,
        auto.metadata.as_ref().unwrap().retained_types.get()
    );
    let failure: Result<(), Diagnostic> =
        cx.with_typed_frame(vec![Value::Bool(true)], Some(vec![Sort::Bool]), |cx| {
            cx.with_typed_binding(Value::Bool(false), Some(&Sort::Bool), |_| {
                Err(Diagnostic::InvalidRead)
            })
        });
    assert_eq!(failure, Err(Diagnostic::InvalidRead));
    let restored = cx.runtime.as_ref().unwrap();
    assert!(matches!(restored.bindings, Cow::Borrowed(_)));
    assert_eq!(restored.bindings.as_ptr(), ground.as_ptr());
    assert_eq!(cx.bindings, [Value::Bool(false)]);
}
#[test]
fn production_set_construction_does_not_prepare_result_sort_metadata() {
    let storage = StorageContext::new(StorageMode::Auto);
    let expression = Expr::MakeSet(Sort::Bool, vec![literal(true)]);
    let mut cx = Context {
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
    assert!(!expression.eval(&mut cx).unwrap().is_dense());
    assert!(storage.metadata.is_none());
    assert!(cx.runtime.is_none());
}
proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 128, failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x5e7f_a11b), ..proptest::test_runner::Config::default() })]
    #[test]
    fn production_and_explicit_set_candidate_preserve_calls_binders_and_every_prefix(
        width in 1usize..=16, members in proptest::prelude::any::<u16>(), inserted in 0usize..16, foreign in proptest::prelude::any::<bool>(),
    ) {
        let keys = Sort::Atom { name: "Key".into(), size: width };
        let set = Expr::MakeSet(keys.clone(), (0..width).filter(|i| members & (1 << i) != 0)
            .map(|i| Expr::Literal(keys.clone(), Value::Atom("Key".into(), i))).collect());
        let mapped = Expr::MapEach(Box::new(set), Box::new(Expr::Call(vec![Expr::Read(Read::Binding(0))], Arc::new(Expr::Read(Read::Binding(0))))));
        let expression = Expr::Insert(Box::new(mapped), Box::new(Expr::Literal(keys,
            Value::Atom(if foreign {"Other"} else {"Key"}.into(), inserted % width))));
        let expected = evaluate(&expression, StorageMode::Generic, None);
        let production = evaluate(&expression, StorageMode::Auto, None);
        let candidate = evaluate_in(&expression, StorageContext::candidate(StorageMode::Auto), None);
        proptest::prop_assert_eq!(&production, &expected);
        proptest::prop_assert_eq!(&candidate, &expected);
        proptest::prop_assert!(!production.0.unwrap().is_dense());
        proptest::prop_assert_eq!(candidate.0.unwrap().is_dense(), !foreign);
        for limit in 0..=expected.1 {
            let expected = evaluate(&expression, StorageMode::Generic, Some(limit));
            proptest::prop_assert_eq!(evaluate(&expression, StorageMode::Auto, Some(limit)), expected.clone());
            proptest::prop_assert_eq!(evaluate_in(&expression, StorageContext::candidate(StorageMode::Auto), Some(limit)), expected);
        }
    }
}

#[test]
fn production_typed_map_boundaries_stay_dense_without_runtime_metadata() {
    let keys = atom();
    let map_sort = Sort::Map(Box::new(keys.clone()), Box::new(Sort::Bool));
    let entries: Vec<_> = (0..3)
        .map(|i| (Value::Atom("Key".into(), i), Value::Bool(i % 2 == 0)))
        .collect();
    let tree = Value::Map(entries.iter().cloned().collect());
    let examples = [
        Expr::Literal(map_sort.clone(), tree.clone()),
        Expr::MakeMap(
            keys.clone(),
            Sort::Bool,
            entries
                .into_iter()
                .map(|(key, value)| {
                    (
                        Expr::Literal(keys.clone(), key),
                        Expr::Literal(Sort::Bool, value),
                    )
                })
                .collect(),
        ),
        Expr::Tabulate(keys.clone(), Box::new(literal(false))),
        Expr::Call(
            vec![literal(true)],
            Arc::new(Expr::Tabulate(keys, Box::new(Expr::Read(Read::Binding(0))))),
        ),
    ];
    for expression in examples {
        let expected = evaluate(&expression, StorageMode::Generic, None);
        let production = evaluate(&expression, StorageMode::Auto, None);
        assert_eq!(production, expected);
        assert!(production.0.unwrap().is_dense());
        for budget in 0..=expected.1 {
            assert_eq!(
                evaluate(&expression, StorageMode::Auto, Some(budget)),
                evaluate(&expression, StorageMode::Generic, Some(budget))
            );
        }
    }
    let nested = Expr::Literal(
        Sort::Record(vec![map_sort.clone(), Sort::Seq(Box::new(map_sort), 1)]),
        Value::Record(vec![tree.clone(), Value::Seq(vec![tree])]),
    );
    let result = evaluate(&nested, StorageMode::Auto, None).0.unwrap();
    let crate::ValueRef::Record(fields) = result.kind() else {
        panic!("record");
    };
    assert!(fields[0].is_dense());
    let crate::ValueRef::Seq(items) = fields[1].kind() else {
        panic!("sequence");
    };
    assert!(items[0].is_dense());
    assert_eq!(
        evaluate(&nested, StorageMode::Auto, None),
        evaluate(&nested, StorageMode::Generic, None)
    );
}
#[test]
fn already_generic_map_updates_have_explicit_production_fallback() {
    let constants = [Value::Map(
        [
            (Value::Bool(false), Value::Bool(false)),
            (Value::Bool(true), Value::Bool(false)),
        ]
        .into(),
    )];
    let sorts = [Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Bool))];
    let expression = Expr::Put(
        Box::new(Expr::Read(Read::Constant(0))),
        Box::new(literal(true)),
        Box::new(literal(true)),
    );
    let execute = |storage: StorageContext, limit| {
        let meter = Meter::new(limit);
        let mut cx = Context {
            constants: &constants,
            current: crate::expression::Current::Slice(&[]),
            next: &[],
            bindings: vec![],
            scope: Default::default(),
            meter: Some(&meter),
            typing: None,
            storage: Some(&storage),
            runtime: storage.runtime_types(&sorts, &[], &[]),
        };
        (expression.eval(&mut cx), meter.work())
    };
    let expected = execute(StorageContext::new(StorageMode::Generic), None);
    let production = execute(StorageContext::new(StorageMode::Auto), None);
    let candidate = execute(StorageContext::candidate(StorageMode::Auto), None);
    assert_eq!(production, expected);
    assert_eq!(candidate, expected);
    assert!(!production.0.unwrap().is_dense());
    assert!(candidate.0.unwrap().is_dense());
    for budget in 0..=expected.1 {
        let reference = execute(StorageContext::new(StorageMode::Generic), Some(budget));
        assert_eq!(
            execute(StorageContext::new(StorageMode::Auto), Some(budget)),
            reference
        );
        assert_eq!(
            execute(StorageContext::candidate(StorageMode::Auto), Some(budget)),
            reference
        );
    }
}
