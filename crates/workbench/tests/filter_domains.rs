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

#[test]
fn sparse_named_filters_do_not_allocate_the_whole_domain() {
    for (count, condition, expected) in [
        (4095, "true", Ok(Outcome::InstanceFound)),
        (4096, "false", Ok(Outcome::InstanceNotFound)),
        (
            4096,
            "true",
            Err(model_workbench::DiagnosticKind::Evaluation),
        ),
    ] {
        let source = format!(
            "model Filter {{
                sig Item
                predicate Selected = {{ e in Item | {condition} }} != {{}}
                scenario S {{ scope Item = exactly {count} }}
                find instance Selected in S
            }}"
        );
        let document = prepare(&source).unwrap();
        let result = check(&document, "S", "Selected", None)
            .map(|report| report.outcome)
            .map_err(|error| error.kind);
        assert_eq!(result, expected, "size={count}, condition={condition}");
    }
}

#[test]
fn scenario_bindings_do_not_evaluate_named_filters() {
    let document = prepare(
        r"
model Binding {
  sig Item
  const selected: Set<Item>
  predicate Nonempty = selected != {}
  scenario S { scope Item = exactly 1 bind selected = { e in Item | true } }
  find instance Nonempty in S
}
",
    )
    .unwrap();
    let error = check(&document, "S", "Nonempty", None).unwrap_err();
    assert_eq!(error.kind, model_workbench::DiagnosticKind::Input);
    assert!(error.message.contains("literal"));
}
