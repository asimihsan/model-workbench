use model_workbench::{DiagnosticKind, Outcome, check, prepare};

#[test]
fn ambiguous_negation_preserves_the_type_error_and_explains_precedence() {
    let source = r"
model Events {
  sig Event
  const open: Set<Event>
  predicate Closed = any e in Event: not e in open
  scenario S { scope Event = exactly 1 }
  find instance Closed in S
}
";
    let document = prepare(source).unwrap();
    let error = check(&document, "S", "Closed", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.span.is_some());
    assert!(error.message.contains("`not` binds before `in`"));
    assert!(error.message.contains("not (item in collection)"));

    let corrected = source.replace("not e in open", "not (e in open)");
    let document = prepare(&corrected).unwrap();
    assert_eq!(
        check(&document, "S", "Closed", None).unwrap().outcome,
        Outcome::InstanceFound
    );
}

#[test]
fn a_negated_boolean_can_still_be_a_membership_element() {
    let document = prepare(
        r"
model Bits {
  const active: Bool
  const bits: Set<Bool>
  predicate InactiveBit = not active in bits
  scenario S { bind active = true bind bits = {false, true} }
  find instance InactiveBit in S
}
",
    )
    .unwrap();
    assert_eq!(
        check(&document, "S", "InactiveBit", None).unwrap().outcome,
        Outcome::InstanceFound
    );
}
