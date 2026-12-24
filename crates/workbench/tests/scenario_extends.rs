//! `scenario Child extends Parent`: what is inherited, what overrides it, what is
//! rejected, and that an extended scenario checks exactly like the scenario written
//! out in full.

use model_workbench::{CheckReport, DiagnosticKind, check, describe, prepare};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

const CONSTANTS: [&str; 3] = ["a", "b", "c"];

/// Three Boolean knobs steer a bounded sequence. Every property's verdict depends on
/// the knobs, and the temporal one also on the fairness assumed.
fn model(scenarios: &str, scenario: &str) -> String {
    format!(
        "model K {{
          sig Item
          const a: Bool
          const b: Bool
          const c: Bool
          var x: Seq<Bool, 3>
          init {{ x == [] }}
          action push() when a and length(x) < 3 {{ x := append(x, b) }}
          action mark() when c and length(x) < 3 {{ x := append(x, true) }}
          invariant Short = length(x) < 2
          predicate Full = length(x) == 3
          predicate Started = not (length(x) == 0)
          temporal Fills = always(Started implies eventually(Full))
          {scenarios}
          check Short in {scenario}
          find reachable Full in {scenario}
          check Fills in {scenario}
        }}"
    )
}

fn checks(source: &str, scenario: &str) -> Vec<Result<CheckReport, (DiagnosticKind, String)>> {
    let document = prepare(source).unwrap();
    ["Short", "Full", "Fills"]
        .into_iter()
        .map(|property| {
            check(&document, scenario, property, None).map_err(|error| (error.kind, error.message))
        })
        .collect()
}

fn input_error(source: &str) -> (String, String) {
    let error = describe(&prepare(source).unwrap()).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input, "{}", error.message);
    let span = error.span.expect("located");
    (error.message, source[span].to_owned())
}

#[test]
fn a_child_inherits_bindings_scopes_and_assumptions_and_overrides_bindings() {
    let extended = model(
        "scenario P { scope Item = {i1, i2} bind a = true bind b = false
             assume weak_fair(push()) }
         scenario C extends P { bind b = true bind c = false }",
        "C",
    );
    let written = model(
        "scenario C { scope Item = {i1, i2} bind a = true bind b = true bind c = false
             assume weak_fair(push()) }",
        "C",
    );
    let (extended, written) = (checks(&extended, "C"), checks(&written, "C"));
    for (left, right) in extended.iter().zip(&written) {
        let (left, right) = (left.as_ref().unwrap(), right.as_ref().unwrap());
        assert_eq!(left.outcome, right.outcome);
        assert_eq!(left.selection.scope, right.selection.scope);
        assert_eq!(left.selection.bindings, right.selection.bindings);
        assert_eq!(left.witness, right.witness);
    }
    // b = true from the child, so the sequence fills and the inherited fairness on push
    // makes Fills hold.
    let outcomes: Vec<_> = extended
        .iter()
        .map(|r| r.as_ref().unwrap().outcome)
        .collect();
    assert_eq!(
        outcomes,
        [
            model_workbench::Outcome::Violation,
            model_workbench::Outcome::Found,
            model_workbench::Outcome::Holds
        ]
    );
}

#[test]
fn a_child_may_rescope_a_signature() {
    let source = model(
        "scenario P { scope Item = {i1, i2} bind a = true bind b = true bind c = false }
         scenario C extends P { scope Item = exactly 1 }",
        "C",
    );
    let report = check(&prepare(&source).unwrap(), "C", "Short", None).unwrap();
    assert_eq!(report.selection.scope["Item"].len(), 1);
}

#[test]
fn the_atom_limit_counts_effective_scopes_only() {
    let source = "model L {
      sig A
      sig B
      predicate Any = true
      scenario Parent { scope A = exactly 4096 scope B = exactly 1 }
      scenario Child extends Parent { scope A = exactly 1 }
      find instance Any in Parent
      find instance Any in Child
    }";
    let document = prepare(source).unwrap();
    let error = check(&document, "Parent", "Any", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Cutoff, "{}", error.message);
    let report = check(&document, "Child", "Any", None).unwrap();
    assert_eq!(report.selection.scope["A"].len(), 1);
}

#[test]
fn unknown_parents_and_cycles_are_rejected_even_without_a_query() {
    let unqueried = |scenarios: &str| {
        model(
            &format!("scenario Q {{ scope Item = exactly 1 }} {scenarios}"),
            "Q",
        )
    };
    assert_eq!(
        input_error(&unqueried("scenario C extends Missing {}")),
        (
            "scenario C extends unknown scenario Missing".into(),
            "Missing".into()
        )
    );
    assert_eq!(
        input_error(&unqueried("scenario C extends C {}")),
        ("scenario C extends itself: C extends C".into(), "C".into())
    );
    let (message, _) = input_error(&unqueried(
        "scenario A extends B {} scenario B extends Cc {} scenario Cc extends A {}",
    ));
    assert_eq!(
        message,
        "scenario A extends itself: A extends B extends Cc extends A"
    );
    // A scenario that leads into a cycle is not named as part of it.
    let (message, _) = input_error(&unqueried(
        "scenario A extends B {} scenario B extends Cc {} scenario Cc extends B {}",
    ));
    assert_eq!(message, "scenario B extends itself: B extends Cc extends B");
}

#[test]
fn a_name_is_still_bound_or_scoped_once_per_scenario() {
    for (child, message) in [
        ("bind a = true bind a = false", "duplicate binding for a"),
        (
            "scope Item = exactly 1 scope Item = exactly 2",
            "duplicate scope for Item",
        ),
    ] {
        let source = model(
            &format!(
                "scenario P {{ scope Item = exactly 1 bind a = true }} scenario C extends P {{ {child} }}"
            ),
            "C",
        );
        assert_eq!(input_error(&source).0, message);
    }
}

#[test]
fn extends_is_a_keyword() {
    let error = prepare("model M { const extends: Bool scenario S {} }").unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
}

/// One scenario's directives, as (constant, value) bindings and assumed actions.
#[derive(Clone, Debug)]
struct Directives {
    binds: Vec<(usize, bool)>,
    assumes: Vec<&'static str>,
    /// `Some(0)` scopes Item by name, `Some(n)` with `exactly n`.
    items: Option<u8>,
}

impl Directives {
    fn text(&self) -> String {
        let mut text = String::new();
        match self.items {
            Some(0) => text.push_str(" scope Item = {i1, i2}"),
            Some(items) => text.push_str(&format!(" scope Item = exactly {items}")),
            None => {}
        }
        for (constant, value) in &self.binds {
            text.push_str(&format!(" bind {} = {value}", CONSTANTS[*constant]));
        }
        for action in &self.assumes {
            text.push_str(&format!(" assume weak_fair({action}())"));
        }
        text
    }
}

fn directives() -> impl Strategy<Value = Directives> {
    (
        prop::collection::btree_map(0..CONSTANTS.len(), any::<bool>(), 0..=3),
        prop::collection::btree_set(prop::sample::select(vec!["push", "mark"]), 0..=2),
        // 0 stands for a named scope; a chain may leave Item unscoped.
        prop::option::of(0u8..=4),
    )
        .prop_map(|(binds, assumes, items)| Directives {
            binds: binds.into_iter().collect(),
            assumes: assumes.into_iter().collect(),
            items,
        })
}

/// What the written-out scenario holds: the ancestors' directives in order, each
/// later scope or binding replacing an earlier one, and every assumption.
fn flatten(chain: &[Directives]) -> Directives {
    let mut binds = std::collections::BTreeMap::new();
    let mut assumes = Vec::new();
    let mut items = None;
    for scenario in chain {
        binds.extend(scenario.binds.iter().copied());
        assumes.extend(scenario.assumes.iter().copied());
        items = scenario.items.or(items);
    }
    Directives {
        binds: binds.into_iter().collect(),
        assumes,
        items,
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        cases: 64,
        ..ProptestConfig::default()
    })]

    /// A chain of up to three scenarios checks exactly like its flattening: the same
    /// verdict, scope, bindings, statistics and witness for every query, or the same
    /// diagnostic.
    #[test]
    fn extending_is_the_same_as_writing_it_out(chain in prop::collection::vec(directives(), 1..=3)) {
        let names = ["S0", "S1", "S2"];
        let leaf = names[chain.len() - 1];
        let extended: String = chain
            .iter()
            .enumerate()
            .map(|(index, scenario)| {
                let parent = if index == 0 { String::new() } else { format!(" extends {}", names[index - 1]) };
                format!("scenario {}{parent} {{{} }}\n", names[index], scenario.text())
            })
            .collect();
        let written = format!("scenario {leaf} {{{} }}", flatten(&chain).text());
        let left = checks(&model(&extended, leaf), leaf);
        let right = checks(&model(&written, leaf), leaf);
        for (left, right) in left.iter().zip(&right) {
            match (left, right) {
                (Ok(left), Ok(right)) => {
                    prop_assert_eq!(left.outcome, right.outcome);
                    prop_assert_eq!(&left.selection.scope, &right.selection.scope);
                    prop_assert_eq!(&left.selection.bindings, &right.selection.bindings);
                    prop_assert_eq!(left.stats, right.stats);
                    prop_assert_eq!(&left.witness, &right.witness);
                    prop_assert_eq!(&left.lasso, &right.lasso);
                }
                (Err(left), Err(right)) => prop_assert_eq!(left, right),
                _ => prop_assert!(false, "{:?} vs {:?}", left.as_ref().map(|r| r.outcome), right.as_ref().map(|r| r.outcome)),
            }
        }
    }
}
