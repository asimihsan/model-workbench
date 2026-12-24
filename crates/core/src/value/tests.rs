use super::*;
use crate::{Sort, storage::LayoutRegistry};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

fn atom(name: &str, size: usize) -> Sort {
    Sort::Atom {
        name: name.into(),
        size,
    }
}
fn hash(value: &Value) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}
fn pack(value: Value, sort: &Sort) -> Value {
    value.pack(sort, &mut LayoutRegistry::candidate())
}
fn equivalent(generic: &Value, dense: &Value) {
    assert_eq!(generic, dense);
    assert_eq!(generic.cmp(dense), std::cmp::Ordering::Equal);
    assert_eq!(hash(generic), hash(dense));
    assert_eq!(format!("{generic:?}"), format!("{dense:?}"));
    assert_eq!(generic, &dense.clone().into_generic());
}
#[test]
fn dense_maps_preserve_logical_operations_and_foreign_key_fallback() {
    let keys = atom("K", 4);
    let sort = Sort::Map(Box::new(keys), Box::new(Sort::Bool));
    let generic = Value::Map(
        (0..4)
            .map(|i| (Value::Atom("K".into(), i), Value::Bool(i % 2 == 0)))
            .collect(),
    );
    let dense = pack(generic.clone(), &sort);
    assert!(dense.is_dense());
    equivalent(&generic, &dense);
    let ValueKind::Map(mut map) = dense.into_kind() else {
        unreachable!()
    };
    assert_eq!(map.get(&Value::Atom("Foreign".into(), 0)), None);
    assert_eq!(
        map.insert(Value::Atom("K".into(), 2), Value::Bool(false)),
        Some(Value::Bool(true))
    );
    assert!(Value::from_map(map.clone()).is_dense());
    map.insert(Value::Atom("Foreign".into(), 0), Value::Bool(true));
    assert!(!Value::from_map(map.clone()).is_dense());
    assert_eq!(map.len(), 5);
    assert_eq!(map.into_iter().count(), 5);
}
#[test]
fn compound_layout_keys_follow_logical_order_and_share_domains() {
    // Enumeration visits {true} before {false,true}; canonical set ordering reverses them.
    let keys = Sort::Set(Box::new(Sort::Bool));
    let sort = Sort::Map(Box::new(keys.clone()), Box::new(Sort::Nat));
    let generic = Value::Map(
        (0..4)
            .map(|i| (keys.decode_generic(i, None).unwrap(), Value::Nat(i)))
            .collect(),
    );
    let dense = pack(generic.clone(), &sort);
    assert!(dense.is_dense());
    equivalent(&generic, &dense);
    let mut registry = LayoutRegistry::new();
    let a = registry.domain(&keys).unwrap();
    let b = registry.domain(&keys).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    for (i, key) in a.keys.as_slice().iter().enumerate() {
        assert_eq!(a.index(key), Some(i));
    }
}
#[test]
fn bitsets_obey_density_boundaries_and_empty_policy() {
    for (width, count, dense) in [
        (256, 1, true),
        (257, 16, false),
        (257, 17, true),
        (4096, 255, false),
        (4096, 256, true),
        (4097, 4097, false),
    ] {
        let sort = Sort::Set(Box::new(atom("K", width)));
        let generic = Value::Set((0..count).map(|i| Value::Atom("K".into(), i)).collect());
        let packed = pack(generic.clone(), &sort);
        assert_eq!(packed.is_dense(), dense, "{width}/{count}");
        equivalent(&generic, &packed);
    }
    let empty = Value::Set(BTreeSet::new());
    assert!(!pack(empty, &Sort::Set(Box::new(Sort::Bool))).is_dense());
    let empty = Value::Map(BTreeMap::new());
    assert!(
        !pack(
            empty,
            &Sort::Map(Box::new(atom("Empty", 0)), Box::new(Sort::Bool))
        )
        .is_dense()
    );
}
#[test]
fn transactional_map_builder_requires_coverage_and_preserves_duplicates() {
    let mut registry = LayoutRegistry::candidate();
    let domain = registry.domain(&Sort::Bool).unwrap();
    let mut builder = MapBuilder::new(Some(domain.clone()));
    assert_eq!(builder.insert(Value::Bool(false), Value::Nat(1)), None);
    assert_eq!(
        builder.insert(Value::Bool(false), Value::Nat(2)),
        Some(Value::Nat(1))
    );
    assert!(!Value::from_map(builder.finish()).is_dense());
    let mut builder = MapBuilder::new(Some(domain.clone()));
    builder.insert(Value::Bool(true), Value::Nat(1));
    builder.insert(Value::Bool(false), Value::Nat(2));
    assert!(Value::from_map(builder.finish()).is_dense());
    let mut builder = MapBuilder::new(Some(domain));
    builder.insert(Value::Bool(true), Value::Nat(1));
    builder.insert(Value::Nat(9), Value::Nat(2));
    let value = Value::from_map(builder.finish());
    assert!(!value.is_dense());
    let ValueRef::Map(map) = value.kind() else {
        unreachable!()
    };
    assert_eq!(map.len(), 2);
}
#[test]
fn invalid_values_do_not_gain_layouts_or_new_validation() {
    let value = Value::Map([(Value::Atom("Foreign".into(), 0), Value::Bool(false))].into());
    assert_eq!(
        pack(
            value.clone(),
            &Sort::Map(Box::new(atom("K", 1)), Box::new(Sort::Bool))
        ),
        value
    );
}

#[test]
fn set_updates_and_nested_mixed_backends_keep_logical_identity() {
    let sort = Sort::Set(Box::new(Sort::Bool));
    let generic = Value::Set([Value::Bool(false)].into());
    let dense = pack(generic.clone(), &sort);
    let ValueKind::Set(mut values) = dense.into_kind() else {
        unreachable!()
    };
    assert!(!values.insert(Value::Bool(false)));
    assert!(values.insert(Value::Bool(true)));
    assert!(Value::from_set(values.clone()).is_dense());
    assert!(!values.contains(&Value::Atom("Foreign".into(), usize::MAX)));
    assert!(values.insert(Value::Atom("Foreign".into(), usize::MAX)));
    assert!(!Value::from_set(values).is_dense());
    let dense_key = pack(generic.clone(), &sort);
    let generic_map = Value::Map([(generic.clone(), Value::Seq(vec![generic]))].into());
    let mixed_map = Value::Map([(dense_key.clone(), Value::Seq(vec![dense_key]))].into());
    equivalent(&generic_map, &mixed_map);
}

#[test]
fn packing_certificates_preserve_buffers_and_updates_invalidate_them() {
    let sort = Sort::Map(
        Box::new(Sort::Bool),
        Box::new(Sort::Set(Box::new(Sort::Bool))),
    );
    let value = Value::Map(
        [false, true]
            .map(|k| (Value::Bool(k), Value::Set([Value::Bool(k)].into())))
            .into(),
    );
    let dense = pack(value, &sort);
    let super::Repr::DenseMap(map) = &dense.0 else {
        unreachable!()
    };
    let buffer = map.values.as_ptr();
    let dense = pack(dense, &sort);
    let super::Repr::DenseMap(map) = &dense.0 else {
        unreachable!()
    };
    assert_eq!(buffer, map.values.as_ptr());
    let ValueKind::Map(mut map) = dense.into_kind() else {
        unreachable!()
    };
    map.insert(Value::Bool(false), Value::Set([Value::Bool(true)].into()));
    let packed = pack(Value::from_map(map), &sort);
    let ValueRef::Map(map) = packed.kind() else {
        unreachable!()
    };
    assert!(map.get(&Value::Bool(false)).unwrap().is_dense());
    let generic = Value::Map([(Value::Bool(false), Value::Nat(0))].into());
    let super::Repr::Map(tree) = &generic.0 else {
        unreachable!()
    };
    let address = tree.get(&Value::Bool(false)).unwrap() as *const Value;
    let generic = generic.into_generic();
    let super::Repr::Map(tree) = &generic.0 else {
        unreachable!()
    };
    assert_eq!(
        address,
        tree.get(&Value::Bool(false)).unwrap() as *const Value
    );
}

mod generated {
    use super::*;
    use proptest::prelude::*;
    fn keys(kind: u8, size: usize) -> Sort {
        match kind {
            0 => atom("K", size),
            1 => Sort::Record(vec![atom("K", size), Sort::Bool]),
            _ => Sort::Set(Box::new(atom("K", size.min(5)))),
        }
    }
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn scalar_record_set_domains_preserve_maps_and_transactional_updates(kind in 0u8..3,size in 1usize..6,values in prop::collection::vec(any::<usize>(),64),selected in prop::collection::vec(any::<bool>(),64),update in any::<usize>()) {
            let keys=keys(kind,size);let width=keys.width().unwrap();
            let sort=Sort::Map(Box::new(keys.clone()),Box::new(Sort::Nat));
            let tree:BTreeMap<_,_>=(0..width).map(|i|(keys.decode_generic(i,None).unwrap(),Value::Nat(values[i]))).collect();
            let generic=Value::Map(tree.clone());let dense=pack(generic.clone(),&sort);equivalent(&generic,&dense);prop_assert!(dense.is_dense());
            let ValueKind::Map(mut dense)=dense.into_kind() else{unreachable!()};let mut reference=tree;
            let key=keys.decode_generic(update%width,None).unwrap();let value=Value::Nat(update);
            prop_assert_eq!(dense.insert(key.clone(),value.clone()),reference.insert(key,value));
            equivalent(&Value::Map(reference),&Value::from_map(dense));
            let mut registry=LayoutRegistry::candidate();let mut builder=MapBuilder::new(registry.domain(&keys));let mut reference=BTreeMap::new();
            for i in 0..width {if selected[i] {let key=keys.decode_generic(i,None).unwrap();let value=Value::Nat(values[i]);prop_assert_eq!(builder.insert(key.clone(),value.clone()),reference.insert(key.clone(),value.clone()));prop_assert_eq!(builder.insert(key.clone(),value.clone()),reference.insert(key,value));}}
            let complete=reference.len()==width;let built=Value::from_map(builder.finish());equivalent(&Value::Map(reference),&built);prop_assert_eq!(built.is_dense(),complete);
        }
        #[test]
        fn mutations_invalidate_recursive_packing_certificates(replacement in any::<bool>(), wrong_type in any::<bool>()) {
            let item=Sort::Set(Box::new(Sort::Bool));let sort=Sort::Map(Box::new(Sort::Bool),Box::new(item));
            let tree=Value::Map([false,true].map(|k|(Value::Bool(k),Value::Set([Value::Bool(k)].into()))).into());
            let ValueKind::Map(mut map)=pack(tree,&sort).into_kind() else{unreachable!()};
            let value=if wrong_type {Value::Nat(7)} else {Value::Set([Value::Bool(replacement)].into())};
            map.insert(Value::Bool(false),value.clone());let updated=Value::from_map(map);
            let super::super::Repr::DenseMap(physical)=&updated.0 else{unreachable!()};prop_assert!(physical.packed_item.is_none());
            let packed=pack(updated,&sort);let ValueRef::Map(map)=packed.kind() else{unreachable!()};
            let result=map.get(&Value::Bool(false)).unwrap();
            if wrong_type {prop_assert_eq!(result,&value);} else {prop_assert!(result.is_dense());}
        }
        #[test]
        fn adaptive_set_density_and_foreign_ordinals(width in 250usize..4200,count in any::<usize>()) {
            let count=count%(width+1);let sort=Sort::Set(Box::new(atom("K",width)));
            let generic=Value::Set((0..count).map(|i|Value::Atom("K".into(),i)).collect());let packed=pack(generic.clone(),&sort);equivalent(&generic,&packed);
            prop_assert_eq!(packed.is_dense(),count>0 && width<=4096 && (width<=256 || count*16>=width));
            let ValueKind::Set(mut set)=packed.into_kind() else{unreachable!()};prop_assert!(!set.contains(&Value::Atom("Other".into(),usize::MAX)));prop_assert!(set.insert(Value::Atom("Other".into(),usize::MAX)));prop_assert!(!Value::from_set(set).is_dense());
        }
    }
}

#[path = "map_policy_tests.rs"]
mod map_policy_tests;

#[test]
fn scalar_updates_keep_certificates_and_dense_buffers() {
    let sort = Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Nat));
    let value = pack(
        Value::Map(
            [
                (Value::Bool(false), Value::Nat(0)),
                (Value::Bool(true), Value::Nat(1)),
            ]
            .into(),
        ),
        &sort,
    );
    let ValueKind::Map(mut map) = value.into_kind() else {
        unreachable!()
    };
    map.insert(Value::Bool(false), Value::Nat(2));
    let value = Value::from_map(map);
    let super::Repr::DenseMap(map) = &value.0 else {
        unreachable!()
    };
    assert!(map.packed_item.is_some());
    let address = map.values.as_ptr();
    let value = pack(value, &sort);
    let super::Repr::DenseMap(map) = &value.0 else {
        unreachable!()
    };
    assert_eq!(address, map.values.as_ptr());
    let ValueKind::Map(mut map) = value.into_kind() else {
        unreachable!()
    };
    map.insert(Value::Bool(false), Value::Bool(false));
    let value = Value::from_map(map);
    let super::Repr::DenseMap(map) = &value.0 else {
        unreachable!()
    };
    assert!(map.packed_item.is_none());
}

#[derive(Default)]
struct HashBytes(Vec<u8>);
impl Hasher for HashBytes {
    fn finish(&self) -> u64 {
        0
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}
fn hash_bytes(value: &impl Hash) -> Vec<u8> {
    let mut state = HashBytes::default();
    value.hash(&mut state);
    state.0
}

mod hot_paths {
    use super::*;
    use proptest::prelude::*;
    fn value(kind: u8, n: usize, flag: bool) -> Value {
        match kind {
            0 => Value::Bool(flag),
            1 => Value::Atom(if flag { "A".into() } else { "B".into() }, n),
            2 => Value::Record(vec![Value::Nat(n), Value::Bool(flag)]),
            3 => Value::Set([Value::Bool(flag)].into()),
            4 => Value::Map(
                [
                    (Value::Bool(false), Value::Nat(n)),
                    (Value::Bool(true), Value::Nat(usize::from(flag))),
                ]
                .into(),
            ),
            5 => Value::Seq(vec![Value::Nat(n), Value::Bool(flag)]),
            _ => Value::Nat(n),
        }
    }
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn direct_scalar_copies_match_clone_and_reject_every_collection(kind in 0u8..7,n in any::<usize>(),flag in any::<bool>()) {
            let original=value(kind,n,flag);
            prop_assert_eq!(original.cloned_scalar().is_some(),original.is_scalar());
            if let Some(copy)=original.cloned_scalar() {
                let reference=original.clone();
                prop_assert_eq!(copy.cmp(&reference),std::cmp::Ordering::Equal);
                prop_assert_eq!(hash_bytes(&copy),hash_bytes(&reference));
                prop_assert_eq!(&copy,&reference);
                prop_assert_eq!(copy,original);
            }
            for sort in [Sort::Map(Box::new(Sort::Bool),Box::new(Sort::Nat)),Sort::Set(Box::new(Sort::Bool))] {
                let candidate=match sort {Sort::Map(..)=>value(4,n,flag),_=>value(3,n,flag)};
                prop_assert!(pack(candidate,&sort).cloned_scalar().is_none());
            }
        }
        #[test]
        fn direct_traits_match_logical_views_and_exact_hash_stream(a in 0u8..7,b in 0u8..7,n in any::<usize>(),m in any::<usize>(),x in any::<bool>(),y in any::<bool>()) {
            let a=value(a,n,x);let b=value(b,m,y);
            prop_assert_eq!(a==b,a.kind()==b.kind());prop_assert_eq!(a.cmp(&b),a.kind().cmp(&b.kind()));
            prop_assert_eq!(hash_bytes(&a),hash_bytes(&a.kind()));prop_assert_eq!(hash_bytes(&a),hash_bytes(&a.clone().into_kind()));
        }
        #[test]
        fn map_fast_paths_ignore_domain_pointer_and_certificate_identity(n in any::<usize>(),m in any::<usize>()) {
            let sort=Sort::Map(Box::new(Sort::Bool),Box::new(Sort::Nat));
            let a=value(4,n,false);let b=value(4,m,true);
            let dense_a=pack(a.clone(),&sort);let dense_b=pack(b.clone(),&sort);
            prop_assert_eq!(dense_a==dense_b,a==b);prop_assert_eq!(dense_a.cmp(&dense_b),a.cmp(&b));
            prop_assert_eq!(hash_bytes(&dense_a),hash_bytes(&a.kind()));
            let clone=dense_a.clone();prop_assert_eq!(clone.cmp(&dense_a),std::cmp::Ordering::Equal);prop_assert_eq!(clone,dense_a);
        }
    }
}

mod accounting_prefixes {
    use super::*;
    use crate::{
        Diagnostic, Meter,
        domain::{DomainError, MAX_VALUE_NODES},
    };
    use proptest::prelude::*;
    fn reference(value: &Value, nodes: &mut usize, meter: &Meter) -> Result<(), Diagnostic> {
        if *nodes >= MAX_VALUE_NODES {
            return Err(DomainError::MaterializationLimit.into());
        }
        meter.charge()?;
        *nodes += 1;
        match value.kind() {
            ValueRef::Record(values) | ValueRef::Seq(values) => {
                for value in values {
                    reference(value, nodes, meter)?;
                }
            }
            ValueRef::Set(values) => {
                for value in values {
                    reference(value, nodes, meter)?;
                }
            }
            ValueRef::Map(values) => {
                for (key, value) in values {
                    reference(key, nodes, meter)?;
                    reference(value, nodes, meter)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn direct_accounting_matches_logical_walk_at_every_prefix(set_keys in any::<bool>(),flag in any::<bool>(),near_limit in any::<bool>()) {
            let keys=if set_keys {Sort::Set(Box::new(Sort::Bool))} else {Sort::Record(vec![Sort::Bool,Sort::Bool])};
            let item=Sort::Record(vec![Sort::Set(Box::new(Sort::Bool)),Sort::Seq(Box::new(Sort::Bool),2)]);
            let sort=Sort::Map(Box::new(keys.clone()),Box::new(item));
            let generic=Value::Map((0..4).map(|i|(keys.decode_generic(i,None).unwrap(),Value::Record(vec![Value::Set([Value::Bool(flag)].into()),Value::Seq(vec![Value::Bool(!flag)])]))).collect());
            let dense=pack(generic.clone(),&sort);
            for value in [&generic,&dense] {
                let mut completion=0;
                reference(value,&mut completion,&Meter::new(None)).unwrap();
                prop_assert!(completion<=1000);
                for budget in 0..=u64::try_from(completion).unwrap()+1 {
                let initial=if near_limit {MAX_VALUE_NODES-2} else {0};
                let mut expected_nodes=initial;let mut actual_nodes=initial;
                let expected_meter=Meter::new(Some(budget));let actual_meter=Meter::new(Some(budget));
                let expected=reference(value,&mut expected_nodes,&expected_meter);
                let actual=value.account_nodes(&mut actual_nodes,Some(&actual_meter));
                prop_assert_eq!(actual,expected);prop_assert_eq!(actual_nodes,expected_nodes);prop_assert_eq!(actual_meter.work(),expected_meter.work());
            }}
        }
    }
}

#[test]
fn production_set_fallback_preserves_set_key_maps_and_existing_backends() {
    let set_sort = Sort::Set(Box::new(Sort::Bool));
    let generic = Value::Set([Value::Bool(false), Value::Bool(true)].into());
    let mut production = LayoutRegistry::new();
    assert!(!production.dense_sets_enabled());
    let fallback = generic.clone().pack(&set_sort, &mut production);
    assert!(!fallback.is_dense());
    equivalent(&generic, &fallback);
    let candidate = pack(generic.clone(), &set_sort);
    assert!(candidate.is_dense());
    let existing = candidate.pack(&set_sort, &mut production);
    assert!(existing.is_dense());
    equivalent(&generic, &existing);
    let map_sort = Sort::Map(Box::new(set_sort.clone()), Box::new(Sort::Bool));
    let map = Value::Map(
        (0..4)
            .map(|i| {
                (
                    set_sort.decode_generic(i, None).unwrap(),
                    Value::Bool(false),
                )
            })
            .collect(),
    );
    let packed = map.clone().pack(&map_sort, &mut production);
    assert!(packed.is_dense());
    equivalent(&map, &packed);
}

mod production_policy {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn production_never_promotes_new_sets_but_candidate_still_exercises_bitsets(width in 1usize..4200,count in any::<usize>()) {
            let count=count%(width+1);let sort=Sort::Set(Box::new(atom("K",width)));
            let generic=Value::Set((0..count).map(|i|Value::Atom("K".into(),i)).collect());
            let production=generic.clone().pack(&sort,&mut LayoutRegistry::new());
            prop_assert!(!production.is_dense());equivalent(&generic,&production);
            let candidate=pack(generic.clone(),&sort);equivalent(&generic,&candidate);
            prop_assert_eq!(candidate.is_dense(),count>0 && width<=4096 && (width<=256 || count*16>=width));
        }
    }
}

#[test]
fn owned_generic_set_conversion_moves_the_original_tree() {
    let tree: BTreeSet<Value> = [Value::Bool(false), Value::Bool(true)].into();
    let key = Value::Bool(false);
    let original = tree.get(&key).unwrap() as *const Value;
    let moved = SetValue::from(tree).into_tree();
    assert_eq!(moved.get(&key).unwrap() as *const Value, original);
}

mod set_tree_conversion {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn dense_owned_sets_convert_to_exact_canonical_reference_contents(kind in 0u8..3,size in 1usize..5,mask in 1usize..256) {
            let item=match kind {0=>atom("K",size),1=>Sort::Record(vec![Sort::Bool,atom("K",size)]),_=>Sort::Set(Box::new(Sort::Bool))};
            let width=item.width().unwrap();
            let tree:BTreeSet<Value>=(0..width).filter(|i|mask&(1<<i)!=0).map(|i|item.decode_generic(i,None).unwrap()).collect();
            let generic=Value::Set(tree.clone());let dense=pack(generic.clone(),&Sort::Set(Box::new(item)));
            prop_assert_eq!(dense.is_dense(),!tree.is_empty());
            let ValueKind::Set(set)=dense.into_kind() else {unreachable!()};
            let converted=set.into_tree();prop_assert_eq!(&converted,&tree);equivalent(&generic,&Value::Set(converted));
        }
    }
}
