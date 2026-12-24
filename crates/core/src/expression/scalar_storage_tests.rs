use super::*;
use crate::{Diagnostic, Meter};
use proptest::prelude::*;

#[test]
fn scalar_identity_precedes_registry_borrow_even_for_incompatible_sorts() {
    let storage = StorageContext::new(StorageMode::Auto);
    let _exclusive_registry_borrow = storage.layouts.as_ref().unwrap().borrow_mut();
    for value in [
        Value::Bool(true),
        Value::Atom("Foreign".into(), usize::MAX),
        Value::Nat(usize::MAX),
    ] {
        for sort in [
            Sort::Bool,
            Sort::Nat,
            Sort::Atom {
                name: "Other".into(),
                size: 0,
            },
            Sort::Map(Box::new(Sort::Bool), Box::new(Sort::Bool)),
        ] {
            assert_eq!(storage.pack(value.clone(), &sort), value);
        }
    }
    for sort in [
        Sort::Bool,
        Sort::Atom {
            name: "Key".into(),
            size: 3,
        },
    ] {
        for ordinal in 0..sort.width().unwrap() {
            for budget in 0..=1 {
                let meter = Meter::new(Some(budget));
                let reference = Meter::new(Some(budget));
                assert_eq!(
                    sort.decode_with_storage(ordinal, Some(&meter), &storage),
                    sort.decode_generic(ordinal, Some(&reference))
                );
                assert_eq!(meter.work(), reference.work());
                assert_eq!(meter.work(), budget);
            }
        }
    }
}
proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x5ca1_a4a6), ..ProptestConfig::default() })]
    #[test]
    fn scalar_decode_and_invalid_public_pairs_preserve_all_budget_prefixes(
        width in 0usize..=32, ordinal in any::<usize>(), kind in 0u8..3,
    ) {
        let atom = Sort::Atom { name: "Key".into(), size: width };
        let value = match kind {
            0 => Value::Bool(ordinal % 2 != 0),
            1 => Value::Atom("Foreign".into(), ordinal),
            _ => Value::Nat(ordinal),
        };
        for storage in [StorageContext::new(StorageMode::Generic), StorageContext::new(StorageMode::Auto), StorageContext::candidate(StorageMode::Auto)] {
            let _exclusive_registry_borrow = storage.layouts.as_ref().map(|registry| registry.borrow_mut());
            for sort in [&Sort::Bool, &Sort::Nat, &atom] {
                // Public malformed scalar/sort pairs retain their exact logical
                // contents; packing remains optional and introduces no error.
                prop_assert_eq!(storage.pack(value.clone(), sort), value.clone());
            }
            for budget in 0..=2 {
                let meter = Meter::new(Some(budget));
                let reference = Meter::new(Some(budget));
                // Out-of-range ordinals deliberately exercise the existing
                // decoder contract without adding validation at the pack step.
                prop_assert_eq!(atom.decode_with_storage(ordinal, Some(&meter), &storage), atom.decode_generic(ordinal, Some(&reference)));
                prop_assert_eq!(meter.work(), reference.work());
                if budget == 0 { prop_assert_eq!(meter.work(), 0); }
            }
        }
        let zero = Meter::new(Some(0));
        prop_assert_eq!(atom.decode_with_storage(ordinal, Some(&zero), &StorageContext::new(StorageMode::Auto)), Err(Diagnostic::WorkLimit));
    }
}
