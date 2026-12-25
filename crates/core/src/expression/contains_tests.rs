//! Differential control for the historical member-first Contains evaluator.
use super::*;
use crate::{Meter, Read, Sort, StorageMode, expression::StorageContext};
use proptest::prelude::*;

fn eager(
    collection: &Expr,
    member: &Expr,
    cx: &mut Context<'_, Value>,
) -> Result<Value, Diagnostic> {
    cx.charge()?;
    let member = member.eval(cx)?;
    let found = match collection.eval(cx)?.into_kind() {
        ValueKind::Set(items) => items.contains(&member),
        ValueKind::Seq(items) => {
            let mut found = false;
            for item in items {
                cx.charge()?;
                if item == member {
                    found = true;
                    break;
                }
            }
            found
        }
        _ => return Err(Diagnostic::TypeMismatch),
    };
    let result = Value::Bool(found);
    result.account_nodes(&mut 0, cx.meter)?;
    Ok(result)
}
fn run(
    input: &Value,
    sort: &Sort,
    collection: &Expr,
    member: &Expr,
    setup: (StorageMode, bool),
    limit: Option<u64>,
    old: bool,
) -> (Result<Value, Diagnostic>, u64) {
    let (mode, candidate) = setup;
    let storage = if candidate {
        StorageContext::candidate(mode)
    } else {
        StorageContext::new(mode)
    };
    let slots = [input.clone()];
    let sorts = [sort.clone()];
    let meter = Meter::new(limit);
    let mut cx = Context {
        constants: &slots,
        current: crate::expression::Current::Slice(&slots),
        next: &slots,
        bindings: slots.to_vec(),
        scope: Default::default(),
        meter: Some(&meter),
        typing: None,
        runtime: storage.runtime_types(&sorts, &sorts, &sorts),
        storage: Some(&storage),
    }
    .with_binding_sorts(&sorts);
    let result = if old {
        eager(collection, member, &mut cx)
    } else {
        Expr::Contains(Box::new(collection.clone()), Box::new(member.clone())).eval(&mut cx)
    };
    (result, meter.work())
}
fn literal(sort: Sort, value: Value) -> Expr {
    Expr::Literal(sort, value)
}
fn compare(input: &Value, sort: &Sort, collection: &Expr, member: &Expr, limits: &[Option<u64>]) {
    for setup in [
        (StorageMode::Generic, false),
        (StorageMode::Auto, false),
        (StorageMode::Auto, true),
    ] {
        for &limit in limits {
            assert_eq!(
                run(input, sort, collection, member, setup, limit, false),
                run(input, sort, collection, member, setup, limit, true),
                "{setup:?} {limit:?}"
            );
        }
    }
}
proptest! {
    #![proptest_config(ProptestConfig {cases:64,failure_persistence:None,rng_seed:proptest::test_runner::RngSeed::Fixed(0xc017_a175),..ProptestConfig::default()})]
    #[test]
    fn borrowed_contains_preserves_every_budget_and_error_order(
        kind in 0u8..7, read in 0u8..5, member_kind in 0u8..5,
        dense in any::<bool>(), flag in any::<bool>(),
    ) {
        let storage = StorageContext::candidate(StorageMode::Auto);
        let map_sort = Sort::Map(Box::new(Sort::Bool),Box::new(Sort::Bool));
        let raw_map = Value::Map([(Value::Bool(false),Value::Bool(false)),
            (Value::Bool(true),Value::Bool(true))].into());
        let map = storage.pack(raw_map.clone(),&map_sort);
        assert!(map.is_dense());
        let other_map = Value::Map([(Value::Bool(false),Value::Bool(true)),
            (Value::Bool(true),Value::Bool(false))].into());
        let (raw,sort) = match kind {
            0 => (Value::Set([Value::Bool(false),Value::Bool(true)].into()),Sort::Set(Box::new(Sort::Bool))),
            1 => (Value::Set(Default::default()),Sort::Set(Box::new(Sort::Bool))),
            2 => (Value::Set([other_map,map.clone()].into()),Sort::Set(Box::new(map_sort.clone()))),
            3 => (Value::Set([Value::Atom("Foreign".into(),usize::MAX)].into()),Sort::Set(Box::new(Sort::Bool))),
            4 => (Value::Seq(vec![Value::Bool(false),Value::Bool(true)]),Sort::Seq(Box::new(Sort::Bool),2)),
            5 => (Value::Bool(false),Sort::Set(Box::new(Sort::Bool))),
            _ => (Value::Set([Value::Record(vec![map.clone()])].into()),Sort::Set(Box::new(Sort::Record(vec![map_sort.clone()])))),
        };
        let input = if dense { storage.pack(raw,&sort) } else { raw };
        let read = match read {0=>Read::Constant(0),1=>Read::Current(0),2=>Read::Next(0),3=>Read::Binding(0),_=>Read::Current(1)};
        let collection = Expr::Read(read);
        let member = match member_kind {
            0 => literal(Sort::Bool,Value::Bool(flag)),
            1 => literal(map_sort,map),
            2 => Expr::Read(Read::Current(1)),
            3 => Expr::Head(Box::new(literal(Sort::Seq(Box::new(Sort::Bool),0),Value::Seq(vec![])))),
            _ => literal(Sort::Bool,Value::Atom("Other".into(),usize::MAX)),
        };
        let prior=run(&input,&sort,&collection,&member,(StorageMode::Generic,false),None,true);
        prop_assert!(prior.1<1000);
        let limits:Vec<_>=std::iter::once(None).chain((0..=prior.1).map(Some)).collect();
        compare(&input,&sort,&collection,&member,&limits);
        // Non-Read collection and Binding deliberately retain the eager fallback.
        compare(&input,&sort,&literal(sort.clone(),input.clone()),&member,&limits);
    }
}
#[test]
fn oversized_set_keeps_member_error_and_accounting_precedence() {
    let input = Value::Set(
        [Value::Seq(vec![
            Value::Bool(true);
            crate::domain::MAX_VALUE_NODES
        ])]
        .into(),
    );
    let sort = Sort::Set(Box::new(Sort::Seq(
        Box::new(Sort::Bool),
        crate::domain::MAX_VALUE_NODES,
    )));
    let limits: Vec<_> = std::iter::once(None)
        .chain((0..40).map(Some))
        .chain((4090..4110).map(Some))
        .collect();
    for read in [
        Read::Constant(0),
        Read::Current(0),
        Read::Next(0),
        Read::Binding(0),
        Read::Current(1),
    ] {
        for member in [
            literal(Sort::Bool, Value::Bool(false)),
            Expr::Read(Read::Current(1)),
        ] {
            compare(&input, &sort, &Expr::Read(read), &member, &limits);
        }
    }
}
