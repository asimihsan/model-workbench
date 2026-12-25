//! The pre-visitor loops remain an independent operational cutoff/error oracle.
use super::*;
use crate::{Meter, Read, Sort, StorageMode, expression::StorageContext};

fn reference(expr: &Expr, cx: &mut Context<'_, Value>) -> Result<Value, Diagnostic> {
    use Expr::*;
    cx.charge()?;
    let result = match expr {
        AllIn(items, body) | AnyIn(items, body) => {
            let any = matches!(expr, AnyIn(..));
            let collection_sort = cx.result_sort(items);
            let item_sort = collection_sort.as_deref().and_then(|sort| match sort {
                Sort::Set(item) => Some(item.as_ref()),
                _ => None,
            });
            for item in set(items.eval(cx)?)? {
                cx.charge()?;
                if cx.with_typed_binding(item, item_sort, |cx| body.predicate(cx))? == any {
                    return Ok(Value::Bool(any));
                }
            }
            Value::Bool(!any)
        }
        Filter(items, body) | MapEach(items, body) => {
            let mut output = BTreeSet::new();
            let mut nodes = 1;
            let collection_sort = cx.result_sort(items);
            let item_sort = collection_sort.as_deref().and_then(|sort| match sort {
                Sort::Set(item) => Some(item.as_ref()),
                _ => None,
            });
            for item in set(items.eval(cx)?)? {
                cx.charge()?;
                if matches!(expr, Filter(..)) {
                    if cx.with_typed_binding(item.clone(), item_sort, |cx| body.predicate(cx))? {
                        insert(&mut output, item, &mut nodes)?;
                    }
                } else {
                    let value = cx.with_typed_binding(item, item_sort, |cx| body.eval(cx))?;
                    insert(&mut output, value, &mut nodes)?;
                }
            }
            Value::Set(output)
        }
        Union(left, right) => {
            let mut output = set(left.eval(cx)?)?.into_tree();
            let mut nodes = 1;
            for value in &output {
                value.account_nodes(&mut nodes, cx.meter)?;
            }
            for value in set(right.eval(cx)?)? {
                cx.charge()?;
                insert(&mut output, value, &mut nodes)?;
            }
            Value::Set(output)
        }
        Subset(left, right) => {
            let left = set(left.eval(cx)?)?;
            let right = set(right.eval(cx)?)?;
            for value in left {
                cx.charge()?;
                if !right.contains(&value) {
                    return Ok(Value::Bool(false));
                }
            }
            Value::Bool(true)
        }
        _ => unreachable!("only ordinary collection loops are reference fixtures"),
    };
    result.account_nodes(&mut 0, cx.meter)?;
    Ok(cx.normalize(result, expr))
}
fn run(
    expr: &Expr,
    input: &Value,
    limit: Option<u64>,
    backend: u8,
    visitor: bool,
) -> (Result<Value, Diagnostic>, u64) {
    let storage = match backend {
        0 => None,
        1 => Some(StorageContext::new(StorageMode::Generic)),
        2 => Some(StorageContext::new(StorageMode::Auto)),
        _ => Some(StorageContext::candidate(StorageMode::Auto)),
    };
    let slots = [input.clone()];
    let sorts = [Sort::Set(Box::new(Sort::Bool))];
    let meter = Meter::new(limit);
    let mut cx = Context {
        constants: &slots,
        current: crate::expression::Current::Slice(&slots),
        next: &slots,
        bindings: vec![],
        scope: Default::default(),
        meter: Some(&meter),
        typing: None,
        runtime: storage
            .as_ref()
            .and_then(|s| s.runtime_types(&sorts, &sorts, &sorts)),
        storage: storage.as_ref(),
    };
    let result = if visitor {
        expr.eval(&mut cx)
    } else {
        reference(expr, &mut cx)
    };
    (result, meter.work())
}
fn boolean(v: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(v))
}
fn set_literal(v: Value) -> Expr {
    Expr::Literal(Sort::Set(Box::new(Sort::Bool)), v)
}
fn empty_head() -> Expr {
    Expr::Head(Box::new(Expr::Literal(
        Sort::Seq(Box::new(Sort::Bool), 0),
        Value::Seq(vec![]),
    )))
}
fn compare(expr: &Expr, input: &Value) {
    for backend in 0..4 {
        let completed = run(expr, input, None, backend, false);
        let work = completed.1;
        let budgets = if work <= 1000 {
            (0..=work + 1).collect::<Vec<_>>()
        } else {
            let mut budgets = vec![0, 1, 2, 7, work / 2, work - 1, work, work + 1];
            let mut seed = 0x5e7e_f017_u64;
            for _ in 0..8 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                budgets.push(seed % (work + 2));
            }
            budgets
        };
        assert_eq!(
            run(expr, input, None, backend, true),
            completed,
            "{expr:?}, backend={backend}, no limit"
        );
        for budget in budgets {
            assert_eq!(
                run(expr, input, Some(budget), backend, true),
                run(expr, input, Some(budget), backend, false),
                "{expr:?}, backend={backend}, budget={budget}"
            );
        }
    }
}
#[test]
fn every_operator_preserves_all_small_prefixes_and_competing_errors() {
    let generic = Value::Set([Value::Bool(false), Value::Bool(true)].into());
    let dense = generic.clone().pack(
        &Sort::Set(Box::new(Sort::Bool)),
        &mut crate::storage::LayoutRegistry::candidate(),
    );
    for input in [&generic, &dense] {
        for body in [
            boolean(false),
            boolean(true),
            Expr::Read(Read::Binding(0)),
            empty_head(),
            Expr::If(
                Box::new(Expr::Read(Read::Binding(0))),
                Box::new(empty_head()),
                Box::new(boolean(false)),
            ),
        ] {
            for expr in [
                Expr::AllIn(
                    Box::new(Expr::Read(Read::Current(0))),
                    Box::new(body.clone()),
                ),
                Expr::AnyIn(
                    Box::new(Expr::Read(Read::Current(0))),
                    Box::new(body.clone()),
                ),
                Expr::Filter(
                    Box::new(Expr::Read(Read::Current(0))),
                    Box::new(body.clone()),
                ),
                Expr::MapEach(Box::new(Expr::Read(Read::Current(0))), Box::new(body)),
            ] {
                compare(&expr, input);
            }
        }
        for right in [
            set_literal(Value::Set(BTreeSet::new())),
            Expr::Read(Read::Current(0)),
            empty_head(),
            boolean(false),
        ] {
            for left in [
                set_literal(Value::Set(BTreeSet::new())),
                Expr::Read(Read::Current(0)),
                empty_head(),
            ] {
                compare(
                    &Expr::Union(Box::new(left.clone()), Box::new(right.clone())),
                    input,
                );
                compare(
                    &Expr::Subset(Box::new(left), Box::new(right.clone())),
                    input,
                );
            }
        }
    }
}
#[test]
fn union_charges_left_nodes_before_evaluating_the_right_error() {
    let oversized = Value::Set(
        [Value::Record(vec![
            Value::Bool(false);
            crate::domain::MAX_VALUE_NODES
        ])]
        .into(),
    );
    let expr = Expr::Union(
        Box::new(Expr::Read(Read::Current(0))),
        Box::new(empty_head()),
    );
    compare(&expr, &oversized);
    assert!(matches!(
        run(&expr, &oversized, None, 0, true).0,
        Err(Diagnostic::Domain(crate::DomainError::MaterializationLimit))
    ));
}

mod generated {
    use super::*;
    use proptest::{prelude::*, test_runner::RngSeed};
    proptest! {
        #![proptest_config(ProptestConfig {cases:128,rng_seed:RngSeed::Fixed(0x5e7e_f017_2026),..ProptestConfig::default()})]
        #[test]
        fn seeded_ordinary_operators_match_every_completion_prefix(mask in 0u8..4,operator in 0u8..6,body_kind in 0u8..5,right_error in any::<bool>()) {
            let generic=Value::Set([false,true].into_iter().enumerate().filter(|(i,_)|mask&(1<<i)!=0).map(|(_,b)|Value::Bool(b)).collect());
            let dense=generic.clone().pack(&Sort::Set(Box::new(Sort::Bool)),&mut crate::storage::LayoutRegistry::candidate());
            let body=match body_kind {0=>boolean(false),1=>boolean(true),2=>Expr::Read(Read::Binding(0)),3=>empty_head(),_=>Expr::If(Box::new(Expr::Read(Read::Binding(0))),Box::new(empty_head()),Box::new(boolean(false)))};
            let items=||Box::new(Expr::Read(Read::Current(0)));
            let expr=match operator {
                0=>Expr::AllIn(items(),Box::new(body)),1=>Expr::AnyIn(items(),Box::new(body)),
                2=>Expr::Filter(items(),Box::new(body)),3=>Expr::MapEach(items(),Box::new(body)),
                4=>Expr::Union(items(),Box::new(if right_error {empty_head()} else {set_literal(Value::Set([Value::Bool(true)].into()))})),
                _=>Expr::Subset(items(),Box::new(if right_error {empty_head()} else {set_literal(Value::Set([Value::Bool(true)].into()))})),
            };
            compare(&expr,&generic);compare(&expr,&dense);
        }
    }
}
