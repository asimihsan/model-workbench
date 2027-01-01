use model_workbench_protocol::check::v2::{
    STUDY_BATCH_MAX_ROWS, SafetyGroupQuery, safety_group_prefix,
};
use proptest::prelude::*;
use std::collections::BTreeMap;

type Query = (u8, u8, &'static str);

fn prefix(queries: &[Query], start: usize) -> usize {
    let names = ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L"];
    safety_group_prefix(queries, start, |&(scenario, property, kind)| {
        SafetyGroupQuery {
            scenario: names[usize::from(scenario)],
            property: names[usize::from(property)],
            kind,
        }
    })
}

fn reference(queries: &[Query], start: usize) -> usize {
    let Some(&(scenario, _, _)) = queries.get(start) else {
        return 0;
    };
    let mut occurrences = BTreeMap::<_, usize>::new();
    for &(s, p, _) in queries {
        *occurrences.entry((s, p)).or_default() += 1;
    }
    for count in (1..=STUDY_BATCH_MAX_ROWS.min(queries.len() - start)).rev() {
        if queries[start..start + count].iter().all(|&(s, p, kind)| {
            s == scenario
                && (kind == "invariant" || kind == "transition_invariant")
                && occurrences[&(s, p)] == 1
        }) {
            return count;
        }
    }
    0
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]
    #[test]
    fn shared_prefix_matches_independent_name_filter_oracle(
        queries in prop::collection::vec(
            (0u8..3, 0u8..12, prop_oneof![
                3 => Just("invariant"),
                3 => Just("transition_invariant"),
                1 => Just("structural_invariant"),
                1 => Just("temporal"),
                1 => Just("reachable"),
            ]),
            1..=32,
        ),
    ) {
        for start in 0..=queries.len() {
            prop_assert_eq!(prefix(&queries, start), reference(&queries, start));
        }
    }
}

#[test]
fn shared_prefix_stops_at_cap_and_duplicates_outside_the_chunk() {
    let mut queries: Vec<_> = (0..9).map(|i| (0, i, "invariant")).collect();
    assert_eq!(prefix(&queries[..7], 0), 7);
    assert_eq!(prefix(&queries[..8], 0), 8);
    assert_eq!(prefix(&queries, 0), 8);
    queries[8].1 = 1;
    assert_eq!(prefix(&queries, 0), 1);
    queries[8].0 = 1;
    assert_eq!(prefix(&queries, 0), 8);
    assert_eq!(prefix(&queries, 8), 1);
    assert_eq!(prefix(&[], 0), 0);
}
