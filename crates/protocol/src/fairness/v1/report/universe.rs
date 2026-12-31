//! Minimality requires a well-defined finite set of distinct points.
use super::{Report, tests::settings_report};
use proptest::prelude::*;
use serde_json::{Value, json};

fn two(a: &[u8], b: &[u8], second: &str) -> Value {
    let mut report = settings_report();
    let mut row = report["rows"][0].clone();
    row["ordinal"] = json!(1);
    row["scenario"] = json!(second);
    row["setting"]["coordinates"] = json!(b);
    report["rows"][0]["setting"]["coordinates"] = json!(a);
    report["rows"].as_array_mut().unwrap().push(row);
    report["request"]["scenarios"] = json!([
        {"ordinal":0,"scenario":"Strong","coordinates":a},
        {"ordinal":1,"scenario":second,"coordinates":b}
    ]);
    report["summary"]["check_work"] = json!("20");
    report
}

fn accepted(report: &Value) -> bool {
    Report::decode(&serde_json::to_vec(report).unwrap()).is_ok()
}

#[test]
fn unlike_dimensions_cannot_establish_two_minima() {
    assert!(!accepted(&two(&[1], &[0, 0], "Weak")));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn only_distinct_incomparable_settings_can_both_be_minimal(
        tail in prop::collection::vec(any::<u8>(),0..=62)
    ){
        let mut a=vec![0,1];
        let mut b=vec![1,0];
        a.extend_from_slice(&tail);
        b.extend_from_slice(&tail);
        prop_assert!(accepted(&two(&a,&b,"Weak")));
        prop_assert!(!accepted(&two(&a,&b,"Strong")));
        prop_assert!(!accepted(&two(&a,&a,"Weak")));
        b.pop();
        prop_assert!(!accepted(&two(&a,&b,"Weak")));
        a.resize(65,0);
        b.resize(65,0);
        prop_assert!(!accepted(&two(&a,&b,"Weak")));
    }
}

#[test]
fn the_empty_vector_is_a_valid_singleton_coordinate() {
    let mut single = settings_report();
    single["request"]["scenarios"][0]["coordinates"] = json!([]);
    single["rows"][0]["setting"]["coordinates"] = json!([]);
    assert!(accepted(&single));
    assert!(!accepted(&two(&[], &[], "Weak")));
}
