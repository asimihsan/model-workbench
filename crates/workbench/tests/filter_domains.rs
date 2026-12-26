use model_workbench::{Outcome, check, prepare};

#[test]
fn named_filters_match_explicit_sets_and_preserve_name_shadowing() {
    let source = r"
model Eligibility {
  sig Item
  enum Flag { Missing, Seen(Bool) }
  const allowed: Set<Item>
  fn selectGiven(Item: Set<Item>): Set<Item> = { e in Item | true }
  invariant Signature = { e in Item | e in allowed } == allowed
  invariant Shadowed = selectGiven(allowed) == allowed
  invariant Enumeration = { v in Flag | v is Seen } == {Seen(false), Seen(true)}
  invariant Booleans = { b in Bool | not b } == {false}
  scenario Empty { scope Item = exactly 0 }
  scenario WithItems { scope Item = {a, b, c} }
  check Signature in Empty expect holds
  check Signature in WithItems expect holds
  check Shadowed in WithItems expect holds
  check Enumeration in WithItems expect holds
  check Booleans in WithItems expect holds
}
";
    let document = prepare(source).unwrap();
    for (scenario, property, configurations) in [
        ("Empty", "Signature", 1),
        ("WithItems", "Signature", 8),
        ("WithItems", "Shadowed", 8),
        ("WithItems", "Enumeration", 8),
        ("WithItems", "Booleans", 8),
    ] {
        let report = check(&document, scenario, property, None).unwrap();
        assert_eq!(report.outcome, Outcome::Holds, "{scenario}/{property}");
        assert_eq!(report.stats.admissible_instances, configurations);
    }
}
