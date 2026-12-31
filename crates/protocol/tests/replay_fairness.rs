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
