use model_workbench::{DiagnosticKind, Outcome, check, prepare};

#[test]
fn cardinality_predicates_agree_with_every_subset_of_three_atoms() {
    for mask in 0..8u8 {
        let members = ["a", "b", "c"]
            .into_iter()
            .enumerate()
            .filter_map(|(index, atom)| (mask & (1 << index) != 0).then_some(atom))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            r"
model Selection {{
  sig Item
  const selected: Set<Item>
  predicate One = exactlyOne(selected)
  predicate AtMostOne = atMostOne(selected)
  scenario S {{
    scope Item = {{a, b, c}}
    bind selected = {{{members}}}
  }}
  find instance One in S
  find instance AtMostOne in S
}}
"
        );
        let document = prepare(&source).unwrap();
        for (property, expected) in [
            ("One", mask.count_ones() == 1),
            ("AtMostOne", mask.count_ones() <= 1),
        ] {
            assert_eq!(
                check(&document, "S", property, None).unwrap().outcome,
                if expected {
                    Outcome::InstanceFound
                } else {
                    Outcome::InstanceNotFound
                },
                "{property}, subset {mask:03b}"
            );
        }
    }
}

#[test]
fn earlier_model_helpers_keep_precedence_over_cardinality_builtins() {
    let document = prepare(
        r"
model Existing {
  fn exactlyOne(value: Bool): Bool = not value
  predicate Test = exactlyOne(false)
  scenario S {}
  find instance Test in S
}
",
    )
    .unwrap();
    assert_eq!(
        check(&document, "S", "Test", None).unwrap().outcome,
        Outcome::InstanceFound
    );
}

#[test]
fn cardinality_builtins_report_nonsets_at_elaboration() {
    let document = prepare(
        r"
model Bad {
  predicate Test = atMostOne(true)
  scenario S {}
  find instance Test in S
}
",
    )
    .unwrap();
    let error = check(&document, "S", "Test", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("atMostOne requires a set"));
}
