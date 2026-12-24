use super::*;
use crate::{Sort, ValueKind, storage::LayoutRegistry};
use proptest::prelude::*;
use std::{ops::ControlFlow, sync::Arc};

fn candidate(tree: BTreeSet<Value>, item: &Sort) -> SetValue {
    let value = Value::Set(tree).pack(
        &Sort::Set(Box::new(item.clone())),
        &mut LayoutRegistry::candidate(),
    );
    let ValueKind::Set(values) = value.into_kind() else {
        unreachable!()
    };
    values
}
#[test]
fn dense_early_exit_clones_only_the_visited_key() {
    let name: Arc<str> = "Visit".into();
    let item = Sort::Atom {
        name: Arc::clone(&name),
        size: 16,
    };
    let mut registry = LayoutRegistry::candidate();
    let value = Value::Set((0..16).map(|i| Value::Atom(Arc::clone(&name), i)).collect())
        .pack(&Sort::Set(Box::new(item)), &mut registry);
    let ValueKind::Set(values) = value.into_kind() else {
        unreachable!()
    };
    let before = Arc::strong_count(&name);
    let mut visited = 0;
    let outcome = values
        .try_visit(|value| -> Result<ControlFlow<()>, ()> {
            visited += 1;
            assert_eq!(Arc::strong_count(&name), before + 1);
            assert_eq!(value, Value::Atom(Arc::clone(&name), 0));
            Ok(ControlFlow::Break(()))
        })
        .unwrap();
    assert_eq!(outcome, ControlFlow::Break(()));
    assert_eq!(visited, 1);
}
#[test]
fn generic_visit_moves_elements_without_cloning() {
    let name: Arc<str> = "Visit".into();
    let values = SetValue::from(
        (0..16)
            .map(|i| Value::Atom(Arc::clone(&name), i))
            .collect::<BTreeSet<_>>(),
    );
    let before = Arc::strong_count(&name);
    let _ = values
        .try_visit(|_value| -> Result<ControlFlow<()>, ()> {
            assert_eq!(Arc::strong_count(&name), before);
            Ok(ControlFlow::Break(()))
        })
        .unwrap();
}
proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn visitor_matches_old_lazy_iteration_for_every_exit(kind in 0u8..3,size in 1usize..5,mask in 0usize..256) {
        let item=match kind {0=>Sort::Atom{name:"K".into(),size},1=>Sort::Record(vec![Sort::Bool,Sort::Atom{name:"K".into(),size}]),_=>Sort::Set(Box::new(Sort::Bool))};
        let tree:BTreeSet<Value>=(0..item.width().unwrap()).filter(|i|mask&(1<<i)!=0).map(|i|item.decode_generic(i,None).unwrap()).collect();
        for values in [SetValue::from(tree.clone()),candidate(tree.clone(),&item)] {
            for stop in 0..=tree.len()+1 {for error in [false,true] {
                let mut expected_seen=Vec::new();let mut expected=Ok(ControlFlow::Continue(()));
                for value in values.clone() {expected_seen.push(value);if expected_seen.len()==stop {expected=if error {Err(stop)} else {Ok(ControlFlow::Break(stop))};break;}}
                let mut actual_seen=Vec::new();
                let actual=values.clone().try_visit(|value|{actual_seen.push(value);if actual_seen.len()==stop {if error {Err(stop)}else{Ok(ControlFlow::Break(stop))}} else {Ok(ControlFlow::Continue(()))}});
                prop_assert_eq!(actual,expected);prop_assert_eq!(actual_seen,expected_seen);
            }}
        }
    }
}
#[test]
fn generic_iterator_hints_follow_reference_after_every_prefix() {
    let tree: std::collections::BTreeSet<_> = (0..9).map(Value::Nat).collect();
    let set = SetValue::from(tree.clone());
    let (mut reference, mut borrowed) = (tree.iter(), set.iter());
    let (mut owned_reference, mut owned) = (tree.clone().into_iter(), set.clone().into_iter());
    for _ in 0..=tree.len() {
        assert_eq!(borrowed.size_hint(), reference.size_hint());
        assert_eq!(owned.size_hint(), owned_reference.size_hint());
        assert_eq!(borrowed.next(), reference.next());
        assert_eq!(owned.next(), owned_reference.next());
    }
}

#[test]
fn generic_and_dense_map_hints_match_remaining_canonical_entries() {
    let tree = [
        (Value::Bool(false), Value::Nat(3)),
        (Value::Bool(true), Value::Nat(7)),
    ]
    .into();
    let generic = Value::Map(tree);
    let sort = Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Nat));
    let dense = generic
        .clone()
        .pack(&sort, &mut LayoutRegistry::candidate());
    assert!(dense.is_dense());
    for value in [generic, dense] {
        let ValueKind::Map(map) = value.into_kind() else {
            unreachable!()
        };
        let (mut borrowed, mut owned) = (map.iter(), map.clone().into_iter());
        for consumed in 0usize..4 {
            let remaining = 2usize.saturating_sub(consumed);
            assert_eq!(borrowed.size_hint(), (remaining, Some(remaining)));
            assert_eq!(owned.size_hint(), (remaining, Some(remaining)));
            assert_eq!(
                borrowed.next().map(|(k, v)| (k.clone(), v.clone())),
                owned.next()
            );
        }
    }
}
