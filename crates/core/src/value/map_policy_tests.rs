use super::*;
use proptest::prelude::*;

#[test]
fn production_two_key_maps_stay_generic_and_three_key_maps_remain_dense() {
    for width in 0..=4 {
        let keys = atom("Policy", width);
        let sort = Sort::Map(Box::new(keys), Box::new(Sort::Bool));
        let generic = Value::Map(
            (0..width)
                .map(|i| (Value::Atom("Policy".into(), i), Value::Bool(false)))
                .collect(),
        );
        let production = generic.clone().pack(&sort, &mut LayoutRegistry::new());
        assert_eq!(production.is_dense(), width >= 3);
        equivalent(&generic, &production);
        let candidate = pack(generic.clone(), &sort);
        assert_eq!(candidate.is_dense(), width > 0);
        equivalent(&generic, &candidate);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn scalar_and_record_map_thresholds_preserve_logical_values(
        width in 0usize..8, compound in any::<bool>(), items in prop::collection::vec(any::<usize>(),8),
    ) {
        let scalar=atom("K",width);
        let keys=if compound {Sort::Record(vec![scalar])} else {scalar};
        let tree:BTreeMap<_,_>=(0..width).map(|i|(keys.decode_generic(i,None).unwrap(),Value::Nat(items[i]))).collect();
        let sort=Sort::Map(Box::new(keys),Box::new(Sort::Nat));
        let generic=Value::Map(tree);
        let production=generic.clone().pack(&sort,&mut LayoutRegistry::new());
        prop_assert_eq!(production.is_dense(),width>=3);
        equivalent(&generic,&production);
        equivalent(&generic,&pack(generic.clone(),&sort));
    }
}
