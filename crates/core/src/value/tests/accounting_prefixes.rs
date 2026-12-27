use super::*;
use crate::{
    Diagnostic, Meter,
    domain::{DomainError, MAX_VALUE_NODES},
};
use proptest::prelude::*;

fn reference(value: &Value, nodes: &mut usize, meter: Option<&Meter>) -> Result<(), Diagnostic> {
    if *nodes >= MAX_VALUE_NODES {
        return Err(DomainError::MaterializationLimit.into());
    }
    if let Some(meter) = meter {
        meter.charge()?;
    }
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
    fn direct_accounting_matches_logical_walk_at_every_prefix(
        set_keys in any::<bool>(),
        flag in any::<bool>(),
        near_limit in any::<bool>(),
        headroom in 0usize..=4,
        prior_work in 0u64..=7,
    ) {
        let keys = if set_keys {
            Sort::Set(Box::new(Sort::Bool))
        } else {
            Sort::Record(vec![Sort::Bool, Sort::Bool])
        };
        let item = Sort::Record(vec![
            Sort::Set(Box::new(Sort::Bool)),
            Sort::Seq(Box::new(Sort::Bool), 2),
        ]);
        let sort = Sort::Map(Box::new(keys.clone()), Box::new(item));
        let generic = Value::Map((0..4).map(|index| {
            let key = keys.decode_generic(index, None).unwrap();
            let item = Value::Record(vec![
                Value::Set([Value::Bool(flag)].into()),
                Value::Seq(vec![Value::Bool(!flag)]),
            ]);
            (key, item)
        }).collect());
        let dense = pack(generic.clone(), &sort);
        prop_assert!(dense.is_dense());
        for value in [&generic, &dense] {
            let mut completion = 0;
            reference(value, &mut completion, None).unwrap();
            prop_assert!(completion <= 1000);
            for budget in 0..=u64::try_from(completion).unwrap() + 1 {
                let initial = if near_limit { MAX_VALUE_NODES - headroom } else { 0 };
                let mut expected_nodes = initial;
                let mut actual_nodes = initial;
                let expected_meter = Meter::new(Some(prior_work + budget));
                let actual_meter = Meter::new(Some(prior_work + budget));
                assert!(expected_meter.try_charge(prior_work));
                assert!(actual_meter.try_charge(prior_work));
                let expected = reference(value, &mut expected_nodes, Some(&expected_meter));
                let actual = value.account_nodes(&mut actual_nodes, Some(&actual_meter));
                prop_assert_eq!(actual, expected);
                prop_assert_eq!(actual_nodes, expected_nodes);
                prop_assert_eq!(actual_meter.work(), expected_meter.work());
            }
        }
    }
}

#[test]
fn leaves_and_empty_collections_keep_size_and_meter_boundary_order() {
    let values = [
        Value::Bool(true),
        Value::Atom("Role".into(), 0),
        Value::Seq(vec![]),
        Value::Record(vec![Value::Nat(3), Value::Bool(false)]),
    ];
    for limit in [None, Some(u64::MAX)] {
        for initial in [0, MAX_VALUE_NODES - 1, MAX_VALUE_NODES, MAX_VALUE_NODES + 1] {
            let expected_meter = Meter::new(limit);
            let actual_meter = Meter::new(limit);
            assert!(expected_meter.try_charge(u64::MAX - 1));
            assert!(actual_meter.try_charge(u64::MAX - 1));
            let mut expected_nodes = initial;
            let mut actual_nodes = initial;
            for value in &values {
                let expected = reference(value, &mut expected_nodes, Some(&expected_meter));
                let actual = value.account_nodes(&mut actual_nodes, Some(&actual_meter));
                assert_eq!(
                    (actual, actual_nodes, actual_meter.work()),
                    (expected, expected_nodes, expected_meter.work())
                );
            }
        }
    }
    let mut expected_nodes = MAX_VALUE_NODES - 1;
    let mut actual_nodes = expected_nodes;
    for value in [&values[1], &values[1]] {
        let expected = reference(value, &mut expected_nodes, None);
        let actual = value.account_nodes(&mut actual_nodes, None);
        assert_eq!((actual, actual_nodes), (expected, expected_nodes));
    }
}
