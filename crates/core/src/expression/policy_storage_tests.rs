use super::*;
use crate::Meter;

fn sort() -> Sort {
    Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Bool))
}
fn value() -> Value {
    Value::Map(
        [
            (Value::Bool(false), Value::Bool(false)),
            (Value::Bool(true), Value::Bool(true)),
        ]
        .into(),
    )
}
#[test]
fn constant_borrowing_and_candidate_promotion_are_explicit() {
    let production = StorageContext::new(StorageMode::Auto);
    let reference = StorageContext::new(StorageMode::Generic);
    let candidate = StorageContext::candidate(StorageMode::Auto);
    let sorts = [sort()];
    let dense = candidate.pack(value(), &sort());
    assert!(dense.is_dense());
    for values in [[value()], [dense]] {
        let bound = production.bind_constants(&values, &sorts);
        assert!(matches!(bound, Cow::Borrowed(_)));
        assert_eq!(bound.as_ptr(), values.as_ptr());
        assert_eq!(bound[0].is_dense(), values[0].is_dense());
        let generic = reference.bind_constants(&values, &sorts);
        assert!(!generic[0].is_dense());
        assert_eq!(generic[0], values[0]);
        let promoted = candidate.bind_constants(&values, &sorts);
        assert!(promoted[0].is_dense());
        assert_eq!(promoted[0], values[0]);
        assert_eq!(
            production
                .constant_value(values[0].clone(), &sort())
                .is_dense(),
            values[0].is_dense()
        );
    }
    assert_eq!(production.temporal_storage_mode(), StorageMode::Generic);
    assert!(!production.compact_relations_enabled());
    assert_eq!(reference.temporal_storage_mode(), StorageMode::Generic);
    assert!(!reference.compact_relations_enabled());
    assert_eq!(candidate.temporal_storage_mode(), StorageMode::Auto);
    assert!(candidate.compact_relations_enabled());
    let forced = StorageContext::candidate(StorageMode::Generic);
    assert_eq!(forced.temporal_storage_mode(), StorageMode::Generic);
    assert!(!forced.compact_relations_enabled());
}
#[test]
fn constant_decoding_keeps_reference_values_and_every_work_prefix() {
    for sort in [
        Sort::Bool,
        Sort::Atom {
            name: "Key".into(),
            size: 3,
        },
        sort(),
        Sort::Record(vec![sort(), Sort::Set(Box::new(Sort::Bool))]),
    ] {
        for ordinal in 0..sort.width().unwrap() {
            let meter = Meter::new(None);
            let expected = sort.decode_generic(ordinal, Some(&meter)).unwrap();
            let work = meter.work();
            for storage in [
                StorageContext::new(StorageMode::Generic),
                StorageContext::new(StorageMode::Auto),
                StorageContext::candidate(StorageMode::Auto),
            ] {
                for budget in 0..=work {
                    let a = Meter::new(Some(budget));
                    let g = Meter::new(Some(budget));
                    assert_eq!(
                        storage.decode_constant(&sort, ordinal, Some(&a)),
                        sort.decode_generic(ordinal, Some(&g))
                    );
                    assert_eq!(a.work(), g.work());
                }
                let actual = storage.decode_constant(&sort, ordinal, None).unwrap();
                assert_eq!(actual, expected);
                if matches!(sort, Sort::Map(..)) {
                    assert_eq!(actual.is_dense(), storage.policy.promote_constants());
                }
            }
        }
    }
}
