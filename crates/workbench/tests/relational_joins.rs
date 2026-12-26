use model_workbench::{DiagnosticKind, Outcome, check, prepare};
use proptest::prelude::*;

const SOURCE: &str = r"
model NotificationRoutes {
  sig Account
  sig Group
  sig Endpoint
  const subscriptions: Rel<Account, Group>
  const routes: Rel<Group, Endpoint>

  fn byHand(a: Account, e: Endpoint): Bool =
    any g in Group: (a, g) in subscriptions and (g, e) in routes

  invariant Composed =
    all a in Account: all e in Endpoint:
      ((a, e) in subscriptions.routes) == byHand(a, e)
  invariant PerAccount =
    all a in Account: all e in Endpoint:
      (e in a.subscriptions.routes) == byHand(a, e)
  predicate HasRoute = subscriptions.routes != {}

  scenario S {
    scope Account = {a, b}
    scope Group = {c, d}
    scope Endpoint = {e, f}
  }
  check Composed in S
  check PerAccount in S
  find instance HasRoute in S
}
";

#[test]
fn join_and_point_lookup_equal_the_quantified_definition() {
    let document = prepare(SOURCE).unwrap();
    for property in ["Composed", "PerAccount"] {
        let report = check(&document, "S", property, None).unwrap();
        assert_eq!(report.outcome, Outcome::Holds, "{property}");
        assert_eq!(report.stats.admissible_instances, 256);
    }
}

proptest! {
    #[test]
    fn joining_fixed_two_by_two_relations_matches_the_bitmask_product(
        left in 0u8..16,
        right in 0u8..16,
    ) {
        let literals = |from: [&str; 2], to: [&str; 2], mask: u8| {
            (0..4).filter(|bit| mask & (1 << bit) != 0)
                .map(|bit| format!("({}, {})", from[bit / 2], to[bit % 2]))
                .collect::<Vec<_>>().join(", ")
        };
        let left_text = literals(["a", "b"], ["c", "d"], left);
        let right_text = literals(["c", "d"], ["e", "f"], right);
        let source = SOURCE.replace(
            "    scope Endpoint = {e, f}",
            &format!("    scope Endpoint = {{e, f}}\n    bind subscriptions = {{{left_text}}}\n    bind routes = {{{right_text}}}"),
        );
        let connected = (0..2).any(|a| (0..2).any(|g| {
            (0..2).any(|e| left & (1 << (2 * a + g)) != 0 && right & (1 << (2 * g + e)) != 0)
        }));
        let document = prepare(&source).unwrap();
        let outcome = check(&document, "S", "HasRoute", None).unwrap().outcome;
        prop_assert_eq!(outcome, if connected { Outcome::InstanceFound } else { Outcome::InstanceNotFound });
        let compiled = model_workbench::satisfiability::compile(&document, "S", "HasRoute").unwrap();
        prop_assert_eq!(compiled.target, if connected { 1 } else { -1 });
    }
}

#[test]
fn joining_different_column_types_is_diagnosed() {
    let source = SOURCE.replace("subscriptions.routes != {}", "routes.subscriptions != {}");
    let document = prepare(&source).unwrap();
    let error = check(&document, "S", "HasRoute", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("join columns have different types"));
}

#[test]
fn duplicate_middle_keys_do_not_duplicate_the_output() {
    let document = prepare(
        r"
model Routes {
  sig Account
  sig Workspace
  sig Group
  sig Endpoint
  const subscriptions: Rel<Account, Workspace, Group>
  const routes: Rel<Group, Endpoint>
  invariant ExactlyOneRoute = exactlyOne(subscriptions.routes)
    and (a, w, e) in subscriptions.routes
  scenario S {
    scope Account = {a}
    scope Workspace = {w}
    scope Group = {g1, g2}
    scope Endpoint = {e}
    bind subscriptions = {(a, w, g1), (a, w, g2)}
    bind routes = {(g1, e), (g2, e)}
  }
  check ExactlyOneRoute in S
}
",
    )
    .unwrap();
    assert_eq!(
        check(&document, "S", "ExactlyOneRoute", None)
            .unwrap()
            .outcome,
        Outcome::Holds
    );
}

#[test]
fn join_result_size_and_search_work_have_exact_cutoffs() {
    let model = |left: usize, right: usize| {
        let names = |prefix: &str, count| {
            (0..count)
                .map(|index| format!("{prefix}{index}"))
                .collect::<Vec<_>>()
        };
        let senders = names("s", left);
        let destinations = names("d", right);
        let entering = senders
            .iter()
            .map(|name| format!("({name}, hub)"))
            .collect::<Vec<_>>();
        let leaving = destinations
            .iter()
            .map(|name| format!("(hub, {name})"))
            .collect::<Vec<_>>();
        prepare(&format!(
            "model Routes {{
                sig Sender sig Hub sig Destination
                const intoHub: Rel<Sender, Hub>
                const outOfHub: Rel<Hub, Destination>
                predicate Connected = intoHub.outOfHub != {{}}
                scenario S {{
                    scope Sender = {{{}}}
                    scope Hub = {{hub}}
                    scope Destination = {{{}}}
                    bind intoHub = {{{}}}
                    bind outOfHub = {{{}}}
                }}
                find instance Connected in S
            }}",
            senders.join(", "),
            destinations.join(", "),
            entering.join(", "),
            leaving.join(", "),
        ))
        .unwrap()
    };
    // The materialized set has one root and three nodes per tuple.
    let full = model(35, 39);
    let report = check(&full, "S", "Connected", None).unwrap();
    assert_eq!(report.outcome, Outcome::InstanceFound);
    let limited = check(&full, "S", "Connected", Some(report.stats.work - 1)).unwrap();
    assert_eq!(limited.outcome, Outcome::Cutoff);
    let formula = model_workbench::satisfiability::compile(&full, "S", "Connected").unwrap();
    assert_eq!(formula.target, 1);
    let oversized = model(36, 38);
    assert_eq!(
        model_workbench::satisfiability::compile(&oversized, "S", "Connected")
            .err()
            .unwrap()
            .kind,
        DiagnosticKind::Cutoff
    );
    let error = check(&oversized, "S", "Connected", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Cutoff);
    assert!(error.message.contains("MaterializationLimit"));
}

#[test]
fn a_join_must_leave_at_least_one_column() {
    let document = prepare(
        r"
model Unary {
  sig Item
  const left: Set<Item>
  const right: Set<Item>
  predicate Bad = left.right != {}
  scenario S { scope Item = exactly 1 }
  find instance Bad in S
}
",
    )
    .unwrap();
    let error = check(&document, "S", "Bad", None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("no output columns"));
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn owned_joins_agree_with_the_quantified_definition_for_all_two_by_two_inputs() {
    use std::num::NonZeroU64;

    use model_workbench::satisfiability::{OwnedStructuralAnswer, solve_owned};

    let document = prepare(SOURCE).unwrap();
    let budget = NonZeroU64::new(1_000_000).unwrap();
    for property in ["Composed", "PerAccount"] {
        assert_eq!(
            solve_owned(&document, "S", property, budget, None).unwrap(),
            OwnedStructuralAnswer::Holds
        );
    }

    let counterexample = prepare(&SOURCE.replace("== byHand(a, e)", "!= byHand(a, e)")).unwrap();
    assert!(matches!(
        solve_owned(&counterexample, "S", "Composed", budget, None).unwrap(),
        OwnedStructuralAnswer::Violation { .. }
    ));
    assert!(matches!(
        solve_owned(&document, "S", "HasRoute", budget, None).unwrap(),
        OwnedStructuralAnswer::Match { .. }
    ));
}
