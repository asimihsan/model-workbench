//! Independent pre-refactor evaluation for ingress-sensitive constructor chains.
use super::*;
use crate::{Diagnostic, Meter, Read, ValueKind};
use proptest::prelude::*;
fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}
fn map_sort() -> Sort {
    Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Bool))
}
fn map() -> Value {
    Value::Map(
        [
            (Value::Bool(false), Value::Bool(false)),
            (Value::Bool(true), Value::Bool(true)),
        ]
        .into(),
    )
}
fn before(expr: &Expr, cx: &mut Context<'_, Value>) -> Result<Value, Diagnostic> {
    cx.charge()?;
    let mismatch = Diagnostic::TypeMismatch;
    let result = match expr {
        Expr::Literal(_, value) => value.clone(),
        Expr::Read(read) => cx.read(*read)?.clone(),
        Expr::Get(map, key) => {
            let ValueKind::Map(values) = before(map, cx)?.into_kind() else {
                return Err(mismatch);
            };
            values.get(&before(key, cx)?).cloned().ok_or(mismatch)?
        }
        Expr::Field(record, index) => {
            let ValueKind::Record(values) = before(record, cx)?.into_kind() else {
                return Err(mismatch);
            };
            values.get(*index).cloned().ok_or(mismatch)?
        }
        Expr::Head(seq) => {
            let ValueKind::Seq(values) = before(seq, cx)?.into_kind() else {
                return Err(mismatch);
            };
            values.into_iter().next().ok_or(Diagnostic::EmptyHead)?
        }
        Expr::Put(map, key, value) => {
            let ValueKind::Map(mut values) = before(map, cx)?.into_kind() else {
                return Err(mismatch);
            };
            values.insert(before(key, cx)?, before(value, cx)?);
            Value::from_map(values)
        }
        Expr::Insert(set, value) => {
            let ValueKind::Set(mut values) = before(set, cx)?.into_kind() else {
                return Err(mismatch);
            };
            values.insert(before(value, cx)?);
            Value::from_set(values)
        }
        Expr::Record(entries) | Expr::MakeSeq(_, _, entries) => {
            let mut values = Vec::new();
            let mut nodes = 1;
            for entry in entries {
                let value = before(entry, cx)?;
                value.account_nodes(&mut nodes, None)?;
                values.push(value);
            }
            if matches!(expr, Expr::Record(_)) {
                Value::Record(values)
            } else {
                Value::Seq(values)
            }
        }
        _ => panic!("reference only covers generated ingress expressions"),
    };
    result.account_nodes(&mut 0, cx.meter)?;
    Ok(cx.normalize(result, expr))
}
fn backend_shape(value: &Value, output: &mut Vec<bool>) {
    output.push(value.is_dense());
    match value.kind() {
        crate::ValueRef::Record(values) | crate::ValueRef::Seq(values) => {
            for value in values {
                backend_shape(value, output)
            }
        }
        crate::ValueRef::Map(values) => {
            for (key, value) in values {
                backend_shape(key, output);
                backend_shape(value, output)
            }
        }
        crate::ValueRef::Set(values) => {
            for value in values.iter() {
                backend_shape(value, output)
            }
        }
        _ => {}
    }
}
fn execute(
    expr: &Expr,
    input: &Value,
    declared: &Sort,
    setup: (StorageMode, bool, bool),
    limit: Option<u64>,
    old: bool,
) -> (Result<Value, Diagnostic>, u64) {
    let (mode, candidate, no_runtime) = setup;
    let storage = if candidate {
        StorageContext::candidate(mode)
    } else {
        StorageContext::new(mode)
    };
    let meter = Meter::new(limit);
    let slots = [input.clone()];
    let sorts = [declared.clone()];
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
    if no_runtime {
        cx.runtime = None;
    }
    let result = if old {
        before(expr, &mut cx)
    } else {
        expr.eval(&mut cx)
    };
    if mode == StorageMode::Generic
        && let Ok(value) = &result
    {
        assert!(
            !value.has_dense_storage(),
            "Generic ingress leaked a dense descendant"
        );
    }
    (result, meter.work())
}
proptest! {
    #![proptest_config(ProptestConfig {cases:64,failure_persistence:None,rng_seed:proptest::test_runner::RngSeed::Fixed(0x1a6e_55a0),..ProptestConfig::default()})]
    #[test]
    fn nested_extractors_and_updates_match_prior_accounting_and_backend_contract(
        kind in 0u8..7, read_kind in 0u8..4, operation in 0u8..9, dense_outer in any::<bool>(),key in any::<bool>(),
    ){
        let candidate=StorageContext::candidate(StorageMode::Auto);
        let leaf=candidate.pack(map(),&map_sort());
        let mut record=vec![leaf.clone(),Value::Seq(vec![leaf.clone()]),Value::Set([leaf.clone()].into())];
        if kind==4 {record[1]=Value::Seq(vec![]);}
        if kind==5 {record.clear();}
        let record_sort=Sort::Record(vec![map_sort(),Sort::Seq(Box::new(map_sort()),1),Sort::Set(Box::new(map_sort()))]);
        let declared=Sort::Map(Box::new(Sort::Bool),Box::new(record_sort));
        let raw=match kind {
            1=>Value::Map([(Value::Bool(false),Value::Record(record))].into()),
            2=>Value::Bool(true),
            3=>Value::Map([(Value::Bool(false),Value::Bool(false)),(Value::Bool(true),Value::Bool(true))].into()),
            6=>Value::Map([(Value::Atom("Foreign".into(),usize::MAX),Value::Record(record))].into()),
            _=>Value::Map([(Value::Bool(false),Value::Record(record.clone())),(Value::Bool(true),Value::Record(record))].into()),
        };
        let input=if dense_outer{candidate.pack(raw,&declared)}else{raw};
        let read=match read_kind{0=>Read::Constant(0),1=>Read::Current(0),2=>Read::Next(0),_=>Read::Binding(0)};
        let get=||Expr::Get(Box::new(Expr::Read(read)),Box::new(boolean(key)));
        let field=|index|Expr::Field(Box::new(get()),index);
        let head=||Expr::Head(Box::new(field(1)));
        let update=|map|Expr::Put(Box::new(map),Box::new(boolean(false)),Box::new(boolean(true)));
        let expression=match operation {
            0=>Expr::Read(read),1=>get(),2=>field(0),3=>head(),4=>update(field(0)),5=>update(head()),
            6=>Expr::Insert(Box::new(field(2)),Box::new(Expr::Literal(map_sort(),leaf))),
            7=>Expr::Record(vec![update(field(0)),head()]),
            _=>Expr::Literal(declared.clone(),input.clone()),
        };
        for(mode,is_candidate,no_runtime)in[(StorageMode::Generic,false,false),(StorageMode::Auto,false,false),(StorageMode::Auto,true,false),(StorageMode::Auto,true,true)]{
            let prior=execute(&expression,&input,&declared,(mode,is_candidate,no_runtime),None,true);
            prop_assert!(prior.1<1000);
            for limit in std::iter::once(None).chain((0..=prior.1).map(Some)){
                let expected=execute(&expression,&input,&declared,(mode,is_candidate,no_runtime),limit,true);
                let actual=execute(&expression,&input,&declared,(mode,is_candidate,no_runtime),limit,false);
                prop_assert_eq!(&actual,&expected);
                if let (Ok(a),Ok(g))=(&actual.0,&expected.0){let mut aa=Vec::new();let mut gg=Vec::new();backend_shape(a,&mut aa);backend_shape(g,&mut gg);prop_assert_eq!(aa,gg);}
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {cases:64,failure_persistence:None,rng_seed:proptest::test_runner::RngSeed::Fixed(0x5ca1_a211),..ProptestConfig::default()})]
    #[test]
    fn scalar_ingress_matches_prior_evaluator_at_every_budget(
        scalar in 0u8..3, ordinal in any::<usize>(), flag in any::<bool>(),
        read_kind in 0u8..4, missing in any::<bool>(), operation in 0u8..5,
        mismatched in any::<bool>(), map_kind in 0u8..3,
    ) {
        let value = match scalar {
            0 => Value::Bool(flag),
            1 => Value::Nat(ordinal),
            _ => Value::Atom("Scalar".into(), ordinal),
        };
        let sort = match scalar {
            0 => Sort::Bool,
            1 => Sort::Nat,
            _ => Sort::Atom { name: "Scalar".into(), size: 4 },
        };
        let declared = if mismatched { map_sort() } else { sort.clone() };
        let slot = usize::from(missing);
        let read = match read_kind {
            0 => Read::Constant(slot), 1 => Read::Current(slot),
            2 => Read::Next(slot), _ => Read::Binding(slot),
        };
        let input = if operation >= 2 {
            match map_kind {
                0 => Value::Map([(Value::Bool(false), value.clone())].into()),
                1 => Value::Map(Default::default()),
                _ => value.clone(),
            }
        } else { value.clone() };
        let expression = match operation {
            0 => Expr::Literal(declared.clone(), value),
            1 => Expr::Read(read),
            _ => Expr::Get(Box::new(Expr::Read(read)), Box::new(if operation == 3 {
                Expr::Read(Read::Current(1))
            } else { boolean(operation == 4) })),
        };
        for setup in [(StorageMode::Generic,false,false),(StorageMode::Auto,false,false),
            (StorageMode::Auto,true,false),(StorageMode::Auto,true,true)] {
            let prior = execute(&expression,&input,&declared,setup,None,true);
            prop_assert!(prior.1 < 1000);
            for limit in std::iter::once(None).chain((0..=prior.1).map(Some)) {
                prop_assert_eq!(execute(&expression,&input,&declared,setup,limit,false),
                    execute(&expression,&input,&declared,setup,limit,true));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {cases:64,failure_persistence:None,rng_seed:proptest::test_runner::RngSeed::Fixed(0xf1e1_d024),..ProptestConfig::default()})]
    #[test]
    fn borrowed_field_matches_eager_projection_at_every_budget(
        read_kind in 0u8..4, missing in any::<bool>(), index in 0usize..8,
        maximal in any::<bool>(), malformed in 0u8..4, packed in any::<bool>(),
    ) {
        let storage = StorageContext::candidate(StorageMode::Auto);
        let map = storage.pack(map(),&map_sort());
        let set_sort = Sort::Set(Box::new(Sort::Bool));
        let set = storage.pack(Value::Set([Value::Bool(false),Value::Bool(true)].into()),&set_sort);
        let declared = Sort::Record(vec![Sort::Bool,map_sort(),set_sort.clone(),
            Sort::Seq(Box::new(map_sort()),1),Sort::Record(vec![map_sort(),set_sort])]);
        let raw = match malformed {
            1 => Value::Bool(false),
            2 => Value::Record(vec![]),
            3 => Value::Record(vec![Value::Map([(Value::Atom("Foreign".into(),usize::MAX),map.clone())].into())]),
            _ => Value::Record(vec![Value::Bool(true),map.clone(),set.clone(),
                Value::Seq(vec![map.clone()]),Value::Record(vec![map,set])]),
        };
        let input=if packed {storage.pack(raw,&declared)} else {raw};
        let slot=usize::from(missing);
        let read=match read_kind {0=>Read::Constant(slot),1=>Read::Current(slot),
            2=>Read::Next(slot),_=>Read::Binding(slot)};
        let index=if maximal {usize::MAX} else {index};
        for source in [Expr::Read(read),Expr::Literal(declared.clone(),input.clone())] {
            let expression=Expr::Field(Box::new(source),index);
            for setup in [(StorageMode::Generic,false,false),(StorageMode::Auto,false,false),
                (StorageMode::Auto,true,false),(StorageMode::Auto,true,true)] {
                let prior=execute(&expression,&input,&declared,setup,None,true);
                prop_assert!(prior.1<1000);
                for limit in std::iter::once(None).chain((0..=prior.1).map(Some)) {
                    let expected=execute(&expression,&input,&declared,setup,limit,true);
                    let actual=execute(&expression,&input,&declared,setup,limit,false);
                    prop_assert_eq!(&actual,&expected);
                    if let (Ok(a),Ok(b))=(&actual.0,&expected.0) {
                        let(mut aa,mut bb)=(Vec::new(),Vec::new());
                        backend_shape(a,&mut aa);backend_shape(b,&mut bb);prop_assert_eq!(aa,bb);
                    }
                }
            }
        }
    }
}
#[test]
fn borrowed_field_accounts_oversized_record_before_index_error() {
    let input = Value::Record(vec![
        Value::Bool(true),
        Value::Seq(vec![Value::Bool(false); crate::domain::MAX_VALUE_NODES]),
    ]);
    let sort = Sort::Record(vec![
        Sort::Bool,
        Sort::Seq(Box::new(Sort::Bool), crate::domain::MAX_VALUE_NODES),
    ]);
    for read in [
        Read::Constant(0),
        Read::Current(0),
        Read::Next(0),
        Read::Binding(0),
        Read::Current(1),
    ] {
        for index in [0, 1, 2, usize::MAX] {
            let expression = Expr::Field(Box::new(Expr::Read(read)), index);
            for setup in [
                (StorageMode::Generic, false, false),
                (StorageMode::Auto, false, false),
                (StorageMode::Auto, true, false),
                (StorageMode::Auto, true, true),
            ] {
                for limit in std::iter::once(None)
                    .chain((0..40).map(Some))
                    .chain((4090..4110).map(Some))
                {
                    assert_eq!(
                        execute(&expression, &input, &sort, setup, limit, false),
                        execute(&expression, &input, &sort, setup, limit, true)
                    );
                }
            }
        }
    }
}

#[test]
fn borrowed_field_retains_unmanaged_context_behavior() {
    let storage = StorageContext::candidate(StorageMode::Auto);
    let input = Value::Record(vec![
        storage.pack(map(), &map_sort()),
        Value::Nat(usize::MAX),
        Value::Atom("Foreign".into(), usize::MAX),
    ]);
    for read in [
        Read::Constant(0),
        Read::Current(0),
        Read::Next(0),
        Read::Binding(0),
        Read::Current(1),
    ] {
        for index in [0, 1, 2, 3, usize::MAX] {
            let expression = Expr::Field(Box::new(Expr::Read(read)), index);
            for limit in std::iter::once(None).chain((0..50).map(Some)) {
                let run = |old| {
                    let meter = Meter::new(limit);
                    let slots = [input.clone()];
                    let mut cx = Context {
                        constants: &slots,
                        current: crate::expression::Current::Slice(&slots),
                        next: &slots,
                        bindings: slots.to_vec(),
                        scope: Default::default(),
                        meter: Some(&meter),
                        typing: None,
                        runtime: None,
                        storage: None,
                    };
                    let result = if old {
                        before(&expression, &mut cx)
                    } else {
                        expression.eval(&mut cx)
                    };
                    (result, meter.work())
                };
                assert_eq!(run(false), run(true));
            }
        }
    }
}
