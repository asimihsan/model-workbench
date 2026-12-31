use model_workbench_protocol::replay_fairness::Explanation;
use proptest::prelude::*;
use serde_json::{Value, json};

fn report(positions: &[u8], strong: bool) -> Value {
    let labels = ["disabled", "enabled", "satisfied"];
    let state = |i| json!([{"name":"n","value":{"kind":"nat","value":i}}]);
    let steps = (0..=positions.len())
        .map(|i| {
            json!({
                "action":"alternate","arguments":[],"destination":state(i%positions.len())
            })
        })
        .collect::<Vec<_>>();
    json!({"work":"1000","lasso":{"loop_start":1},"witness":{"initial":state(0),"steps":steps},
    "fairness":{"kind":"replay_fairness_v1","loop_start":1,"loop_positions":positions.len(),
        "grounded_rules":1,"rules":[{"action":"acquire","arguments":[],
            "strength":if strong {"strong"}else{"weak"},
            "enabled_count":positions.iter().filter(|&&x|x!=0).count(),
            "satisfied_count":positions.iter().filter(|&&x|x==2).count(),
            "positions":positions.iter().take(128).map(|&x|labels[x as usize]).collect::<Vec<_>>()
        }]}})
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(80))]
    #[test]
    fn a_loop_accepts_exactly_when_the_obligation_is_met(
        positions in prop::collection::vec(0u8..3,2..16), strong in any::<bool>()
    ) {
        let required = if strong {positions.iter().any(|&x|x!=0)} else {positions.iter().all(|&x|x!=0)};
        let mut data=report(&positions,strong);
        prop_assert_eq!(Explanation::from_report(&data).is_some(),!required || positions.contains(&2));
        data["fairness"]["rules"][0]["enabled_count"] = json!(positions.len()+1);
        prop_assert!(Explanation::from_report(&data).is_none());
    }
}

#[test]
fn the_unshown_tail_has_one_position_not_two() {
    let mut positions = vec![0; 128];
    positions.push(2);
    let mut data = report(&positions, true);
    assert!(Explanation::from_report(&data).is_some());
    data["fairness"]["rules"][0]["enabled_count"] = json!(2);
    assert!(Explanation::from_report(&data).is_none());
    data["fairness"]["rules"][0]["enabled_count"] = json!(1);
    data["lasso"]["loop_start"] = json!(0);
    assert!(Explanation::from_report(&data).is_none());
}

#[test]
fn unchanged_pairs_cannot_discharge_fairness_even_outside_the_sample() {
    for label in ["@stutter", "alternate"] {
        let mut data = report(&[2], false);
        data["witness"]["steps"][1]["action"] = json!(label);
        assert!(Explanation::from_report(&data).is_none());
    }
    let mut positions = vec![0; 128];
    positions.push(2);
    let mut data = report(&positions, true);
    let steps = &mut data["witness"]["steps"];
    steps[128]["destination"] = steps[129]["destination"].clone();
    assert!(Explanation::from_report(&data).is_none());
}

#[test]
fn action_identity_and_repeated_sources_constrain_the_sample() {
    let mut data = report(&[0, 1], false);
    assert!(Explanation::from_report(&data).is_some());
    data["work"] = json!("1");
    assert!(Explanation::from_report(&data).is_none());
    data["work"] = json!("1000");
    data["witness"]["steps"][2]["action"] = json!("acquire");
    assert!(Explanation::from_report(&data).is_none());
    data["witness"]["steps"][2]["action"] = json!("alternate");
    data["witness"]["steps"][1]["destination"] = data["witness"]["steps"][2]["destination"].clone();
    assert!(Explanation::from_report(&data).is_none());
}

fn disabling_report(positions: &[u8]) -> Value {
    let mut data = report(positions, false);
    let sources = positions
        .iter()
        .zip(positions.iter().cycle().skip(1))
        .enumerate()
        .filter_map(|(i, (&from, &to))| (from != 0 && to == 0).then_some(i + 1))
        .collect::<Vec<_>>();
    data["disabling_edges"] = json!({"kind":"replay_disabling_v1","rules":[{"count":sources.len(),"sources":sources.iter().take(128).collect::<Vec<_>>()}]});
    data
}

fn valid_edges(data: &Value) -> bool {
    Explanation::from_report(data)
        .and_then(|rules| {
            model_workbench_protocol::replay_fairness::Disabling::from_report(data, &rules)
        })
        .is_some()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn include_the_closing_pair_and_all_satisfying_sources(mut positions in prop::collection::vec(0u8..3,2..32)) {
        positions[0]=0;
        let mut data=disabling_report(&positions);
        prop_assert!(valid_edges(&data));
        let row=&mut data["disabling_edges"]["rules"][0];
        if row["count"]==0 {
            *row=json!({"count":1,"sources":[1]});
        } else {
            row["sources"][0]=json!(1);
        }
        prop_assert!(!valid_edges(&data));
    }
}

#[test]
fn absolute_sources_extend_beyond_the_position_sample_but_only_128_are_retained() {
    for n in [128, 129, 256, 258] {
        let positions = (0..n)
            .map(|i| if i % 2 == 0 { 0 } else { 2 })
            .collect::<Vec<_>>();
        let mut data = disabling_report(&positions);
        assert!(valid_edges(&data));
        let row = &mut data["disabling_edges"]["rules"][0];
        assert_eq!(row["count"], n / 2);
        assert_eq!(row["sources"].as_array().unwrap().len(), 128.min(n / 2));
        row["sources"].as_array_mut().unwrap().pop();
        assert!(!valid_edges(&data));
    }
    let mut data = disabling_report(&[0, 2, 0, 1]);
    for wrong in [
        json!([0, 4]),
        json!([2, 2]),
        json!([2, 3]),
        json!([2, 5]),
        json!([4, 2]),
    ] {
        data["disabling_edges"]["rules"][0]["sources"] = wrong;
        assert!(!valid_edges(&data));
    }
}

#[test]
fn omitted_falls_need_space_after_the_last_retained_source() {
    let positions = (0..258)
        .map(|i| if i % 2 == 0 { 0 } else { 2 })
        .collect::<Vec<_>>();
    let mut data = disabling_report(&positions);
    data["disabling_edges"]["rules"][0]["sources"][127] = json!(258);
    assert!(!valid_edges(&data));
}

#[test]
fn the_only_unseen_position_cannot_spend_an_already_observed_enabled_count() {
    let mut positions = vec![1; 129];
    positions[0] = 0;
    positions[128] = 0;
    let mut data = disabling_report(&positions);
    assert!(valid_edges(&data));
    data["disabling_edges"]["rules"][0]["sources"] = json!([129]);
    assert!(!valid_edges(&data));
}

#[test]
fn truncated_counts_match_independent_enumeration_of_short_endings() {
    use std::collections::BTreeSet;
    for first in [0, 1] {
        for last in [0, 1] {
            let mut positions = vec![0; 132];
            positions[0] = first;
            positions[127] = last;
            let mut possible = BTreeSet::new();
            for mask in 0..16 {
                for i in 0..4 {
                    positions[128 + i] = (mask >> i) & 1;
                }
                let enabled = positions.iter().filter(|&&x| x != 0).count();
                let mut cycle = positions.clone();
                cycle.push(first);
                let edges = cycle
                    .windows(2)
                    .enumerate()
                    .filter(|(_, pair)| *pair == [1, 0])
                    .map(|(offset, _)| offset + 1)
                    .collect::<Vec<_>>();
                possible.insert((enabled, edges));
            }
            let mut data = disabling_report(&positions);
            for enabled in 0..=6 {
                data["fairness"]["rules"][0]["enabled_count"] = json!(enabled);
                for mask in 0..32 {
                    let mut edges = if first == 1 { vec![1] } else { vec![] };
                    edges.extend((0..5).filter(|i| mask & (1 << i) != 0).map(|i| 128 + i));
                    data["disabling_edges"]["rules"][0] =
                        json!({"count":edges.len(),"sources":edges});
                    assert_eq!(
                        valid_edges(&data),
                        possible.contains(&(enabled, edges)),
                        "first={first} last={last} mask={mask} enabled={enabled}"
                    );
                }
            }
        }
    }
}

#[test]
fn an_omitted_disabling_transition_still_requires_a_changing_pair() {
    let positions = (0..258).map(|i| (i % 2) as u8).collect::<Vec<_>>();
    let mut data = disabling_report(&positions);
    assert!(valid_edges(&data));
    let steps = &mut data["witness"]["steps"];
    steps[257]["destination"] = steps[258]["destination"].clone();
    assert!(Explanation::from_report(&data).is_some());
    assert!(!valid_edges(&data));
}

fn compatible_diagnoses(cases: &[usize]) -> bool {
    use model_workbench_protocol::{
        replay_fairness::{Disabling, DisablingRow},
        replay_guards::Guards,
    };
    let disabling = Disabling::Loop {
        rules: vec![DisablingRow {
            count: cases.len(),
            sources: (0..cases.len()).map(|i| 2 * i).collect(),
        }],
    };
    let kinds = [
        json!({"status":"relation_without_changing_successor"}),
        json!({"status":"false_guard","span":null}),
        json!({"status":"unchanged_update"}),
        json!({"status":"unavailable"}),
    ];
    let edges = cases
        .iter()
        .enumerate()
        .map(|(i, &kind)| {
            json!({
                "source":2*i,"rule":0,"evidence":kinds[kind]
            })
        })
        .collect::<Vec<_>>();
    let raw = json!({"kind":"replay_guards_v1","work":"100","work_limit":"1000","unstarted":0,"exhausted":false,"edges":edges});
    Guards::read(&raw, &disabling, "", 1000).is_some()
}

#[test]
fn a_false_guard_cannot_be_followed_by_a_relation_for_the_same_rule() {
    assert!(!compatible_diagnoses(&[1, 0]));
    assert!(!compatible_diagnoses(&[0, 3, 2]));
    assert!(compatible_diagnoses(&[1, 3, 2]));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn one_grounded_action_cannot_switch_between_relation_and_update(
        cases in prop::collection::vec(0usize..4,1..9)
    ) {
        let mixed=cases.contains(&0) && (cases.contains(&1)||cases.contains(&2));
        prop_assert_eq!(compatible_diagnoses(&cases),!mixed);
    }
}
