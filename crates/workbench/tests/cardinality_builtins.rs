use model_workbench::{DiagnosticKind, Outcome, check, prepare};

#[test]
fn cardinality_predicates_agree_with_every_subset_of_six_atoms() {
    for mask in 0..64u8 {
        let members = ["a", "b", "c", "d", "e", "f"]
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
  predicate Count = cardinality(selected) == {}
  predicate Equivalent = (cardinality(selected) == 1) == One
    and (cardinality(selected) < 2) == AtMostOne
  scenario S {{
    scope Item = {{a, b, c, d, e, f}}
    bind selected = {{{members}}}
  }}
  find instance One in S
  find instance AtMostOne in S
  find instance Count in S
  find instance Equivalent in S
}}
",
            mask.count_ones()
        );
        let document = prepare(&source).unwrap();
        for (property, expected) in [
            ("One", mask.count_ones() == 1),
            ("AtMostOne", mask.count_ones() <= 1),
            ("Count", true),
            ("Equivalent", true),
        ] {
            assert_eq!(
                check(&document, "S", property, None).unwrap().outcome,
                if expected {
                    Outcome::InstanceFound
                } else {
                    Outcome::InstanceNotFound
                },
                "{property}, subset {mask:06b}"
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
  fn cardinality(value: Bool): Bool = not value
  predicate Test = exactlyOne(false) and cardinality(false)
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
  const queue: Seq<Bool, 1>
  const table: TotalMap<Bool, Bool>
  predicate Test = atMostOne(true)
  predicate CountBool = cardinality(true) == 0
  predicate CountSeq = cardinality(queue) == 0
  predicate CountMap = cardinality(table) == 0
  scenario S {}
  find instance Test in S
  find instance CountBool in S
  find instance CountSeq in S
  find instance CountMap in S
}
",
    )
    .unwrap();
    let error = check(&document, "S", "Test", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("atMostOne requires a set"));
    for property in ["CountBool", "CountSeq", "CountMap"] {
        let error = check(&document, "S", property, None).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input, "{property}");
        assert!(
            error.message.contains("cardinality requires a set"),
            "{error}"
        );
    }
}

#[test]
fn cardinality_counts_distinct_values_and_relation_tuples() {
    let document = prepare(
        r"
model Counts {
  enum Node { A, B }
  const nodes: Set<Node>
  const links: Rel<Node, Node>
  fn count(): Nat = cardinality(nodes)
  predicate Direct = count() == 2
  predicate Comprehension = cardinality({n in Node | n in nodes and n != B}) == 1
  predicate Relation = cardinality(links) == 2
  scenario S {
    bind nodes = {A, B, A, B}
    bind links = {(A, B), (B, A), (A, B)}
  }
  find instance Direct in S
  find instance Comprehension in S
  find instance Relation in S
}
",
    )
    .unwrap();
    for property in ["Direct", "Comprehension", "Relation"] {
        let full = check(&document, "S", property, None).unwrap();
        assert_eq!(full.outcome, Outcome::InstanceFound, "{property}");
        for (budget, expected) in [
            (full.stats.work - 1, Outcome::Cutoff),
            (full.stats.work, Outcome::InstanceFound),
        ] {
            assert_eq!(
                check(&document, "S", property, Some(budget))
                    .unwrap()
                    .outcome,
                expected,
                "{property}: work limit {budget}"
            );
        }
    }
}

#[test]
fn cardinality_preserves_argument_errors_and_short_circuiting() {
    let document = prepare(
        r"
model Partial {
  const empty: Seq<Bool, 1>
  fn bad(): Set<Bool> = {head(empty)}
  predicate Exposed = cardinality(bad()) == 0
  predicate Protected = true or cardinality(bad()) == 0
  scenario S { bind empty = [] }
  find instance Exposed in S
  find instance Protected in S
}
",
    )
    .unwrap();
    let error = check(&document, "S", "Exposed", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Evaluation);
    assert!(error.message.contains("EmptyHead"));
    let full = check(&document, "S", "Protected", None).unwrap();
    assert_eq!(full.outcome, Outcome::InstanceFound);
    for (budget, expected) in [
        (full.stats.work - 1, Outcome::Cutoff),
        (full.stats.work, Outcome::InstanceFound),
    ] {
        assert_eq!(
            check(&document, "S", "Protected", Some(budget))
                .unwrap()
                .outcome,
            expected
        );
    }
}

#[test]
fn cardinality_quorums_match_the_published_guards() {
    // The original tutorial is preserved as an independent guard expression.
    let one_round = include_str!("../../../examples/ben-or/one_round.model");
    let scheduled = include_str!("../../../examples/ben-or/two_round_schedules.model");
    let variants = [
        (
            one_round,
            one_round
                .replace(
                    "any p in support: not atMostOne({q in support | q != p})",
                    "2 < cardinality(support)",
                )
                .replace(
                    "not atLeastThree({p in Replica | not (p in support)})",
                    "3 < cardinality(support)",
                ),
            &[
                ("Default", "Agreement"),
                ("EarlyEndorse", "Agreement"),
                ("EarlyDecide", "Agreement"),
                ("EarlyBoth", "Agreement"),
                ("NoDecisions", "SomeoneDecides"),
            ][..],
        ),
        (
            scheduled,
            scheduled
                .replace(
                    "any p in support: not atMostOne({q in support | q != p})",
                    "2 < cardinality(support)",
                )
                .replace(
                    "not atLeastThree({p in Replica | not (p in support)})",
                    "3 < cardinality(support)",
                ),
            &[
                ("OriginalDecisionSchedule", "Agreement"),
                ("OriginalEndorsementSchedule", "Finality"),
                ("RelaxedDecision", "Agreement"),
                ("RelaxedDecision", "Finality"),
                ("RelaxedEndorsement", "Agreement"),
                ("RelaxedEndorsement", "Finality"),
            ][..],
        ),
    ];
    for (legacy, counted, checks) in variants {
        assert!(counted.contains("2 < cardinality(support)"));
        assert!(counted.contains("3 < cardinality(support)"));
        let legacy = prepare(legacy).unwrap();
        let counted = prepare(&counted).unwrap();
        for &(scenario, property) in checks {
            let original = check(&legacy, scenario, property, Some(25_000_000)).unwrap();
            let count = check(&counted, scenario, property, Some(25_000_000)).unwrap();
            assert_ne!(original.outcome, Outcome::Cutoff, "{scenario}/{property}");
            assert_eq!(original.outcome, count.outcome, "{scenario}/{property}");
            assert_eq!(
                original.stats.states, count.stats.states,
                "{scenario}/{property}"
            );
            assert_eq!(
                original.stats.named_edges, count.stats.named_edges,
                "{scenario}/{property}"
            );
            assert_eq!(original.witness, count.witness, "{scenario}/{property}");
        }
    }
}
