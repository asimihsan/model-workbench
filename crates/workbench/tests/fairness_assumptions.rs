use model_workbench::{
    DiagnosticKind, FairnessKind, ReplayOptions, Value, check, encode_trace,
    inspect_fairness_assumptions, prepare, replay_with_fairness,
};
use proptest::prelude::*;

const MODEL: &str = r"
model Delivery {
  sig Client
  sig Empty
  const chosen: Client
  const allowed: Bool
  fact Allowed = allowed
  var done: Bool
  init { not done }
  action deliver(c: Client) when false { done := true }
  action retry(c: Client) when false { done := true }
  invariant Safe = true
  temporal Progress = always(true implies eventually(done))

  scenario Base {
    scope Client = {a, b}
    scope Empty = exactly 0
    bind chosen = a
    bind allowed = true
    // β marks a multi-byte offset before the first directive.
    assume all c in Client: weak_fair(deliver(c))
    assume all x in Empty: weak_fair(deliver(chosen))
  }
  scenario Child extends Base {
    scope Client = {b, a}
    bind chosen = b
    assume all c in Client: weak_fair(deliver(chosen))
    assume strong_fair(deliver(chosen))
    assume weak_fair(retry(chosen))
  }
  scenario Denied extends Child { bind allowed = false }

  check Progress in Child
  check Progress in Denied
  check Safe in Child
}
";

#[test]
fn reports_inherited_and_repeated_contributions_at_exact_byte_ranges() {
    let document = prepare(MODEL).unwrap();
    let report = inspect_fairness_assumptions(&document, "Child", "Progress", None, None).unwrap();
    assert_eq!(report.scenario, "Child");
    assert_eq!(report.property, "Progress");
    assert_eq!(report.source_sha256.len(), 64);
    assert_eq!(
        report
            .groups
            .iter()
            .map(|group| group.declaring_scenario.as_str())
            .collect::<Vec<_>>(),
        ["Base", "Base", "Child", "Child", "Child"],
    );
    assert_eq!(
        report
            .groups
            .iter()
            .map(|group| &MODEL[group.span.clone()])
            .collect::<Vec<_>>(),
        [
            "assume all c in Client: weak_fair(deliver(c))",
            "assume all x in Empty: weak_fair(deliver(chosen))",
            "assume all c in Client: weak_fair(deliver(chosen))",
            "assume strong_fair(deliver(chosen))",
            "assume weak_fair(retry(chosen))",
        ],
    );
    assert_eq!(
        report
            .groups
            .iter()
            .map(|group| group.obligation_indices.as_slice())
            .collect::<Vec<_>>(),
        [&[0, 1][..], &[], &[0, 0], &[2], &[3]],
    );
    assert_eq!(report.groups[1].kind, FairnessKind::Weak);
    assert_eq!(report.obligations[0].arguments[0].value.to_string(), "b");
    assert_eq!(report.obligations[1].arguments[0].value.to_string(), "a");
    assert_eq!(report.obligations[2].kind, FairnessKind::Strong);
    assert_eq!(report.obligations[3].action, "retry");

    let pin = &report.instance;
    let pinned =
        inspect_fairness_assumptions(&document, "Child", "Progress", Some(pin), None).unwrap();
    assert_eq!(report.groups, pinned.groups);
    assert_eq!(report.obligations, pinned.obligations);
    assert_eq!(report.instance, pinned.instance);

    let free = prepare(
        &MODEL
            .replace("bind chosen = a", "")
            .replace("bind chosen = b", ""),
    )
    .unwrap();
    assert_eq!(
        inspect_fairness_assumptions(&free, "Child", "Progress", None, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::Unsupported,
    );
    assert_eq!(
        inspect_fairness_assumptions(&free, "Child", "Progress", Some(pin), None)
            .unwrap()
            .obligations,
        report.obligations,
    );
    let mut wrong_pin = pin.clone();
    wrong_pin
        .bindings
        .iter_mut()
        .find(|binding| binding.name == "allowed")
        .unwrap()
        .value = Value::Bool(false);
    assert_eq!(
        inspect_fairness_assumptions(&document, "Child", "Progress", Some(&wrong_pin), None)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input,
    );
    assert_eq!(
        inspect_fairness_assumptions(&document, "Denied", "Progress", None, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::NoInstance,
    );
    assert_eq!(
        inspect_fairness_assumptions(&document, "Child", "Safe", None, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::Unsupported,
    );
}

#[test]
fn stops_atomically_on_faulty_grounding_and_skips_initialization() {
    let no_initial = prepare(&MODEL.replace("init { not done }", "init { false }")).unwrap();
    let inspection =
        inspect_fairness_assumptions(&no_initial, "Child", "Progress", None, None).unwrap();
    assert_eq!(inspection.obligations.len(), 4);
    assert_eq!(
        check(&no_initial, "Child", "Progress", None)
            .unwrap_err()
            .kind,
        DiagnosticKind::NoInitialState,
    );

    let bad_argument = MODEL
        .replace(
            "const allowed: Bool",
            "const allowed: Bool\n  const queue: Seq<Client,0>",
        )
        .replace(
            "bind allowed = true",
            "bind allowed = true\n    bind queue = []",
        )
        .replace(
            "assume weak_fair(retry(chosen))",
            "assume weak_fair(retry(head(queue)))",
        );
    let bad_argument = prepare(&bad_argument).unwrap();
    assert_eq!(
        inspect_fairness_assumptions(&bad_argument, "Child", "Progress", None, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::Evaluation,
    );
}

#[test]
fn bounds_duplicate_occurrences_and_argument_materialization() {
    let make = |scope: usize, assumptions: &str| {
        let source = format!(
            "model Bounded {{
               sig Client
               var done: Bool
               init {{ not done }}
               action skip() when false {{ done := true }}
               action deliver(c: Client, useful: Bool) when false {{ done := useful }}
               temporal Progress = always(true implies eventually(done))
               scenario S {{ scope Client = exactly {scope} {assumptions} }}
               check Progress in S
             }}",
        );
        prepare(&source).unwrap()
    };

    let many_duplicates = "assume all c in Client: weak_fair(skip())";
    let exact = make(4096, many_duplicates);
    let report = inspect_fairness_assumptions(&exact, "S", "Progress", None, None).unwrap();
    assert_eq!(report.obligations.len(), 1);
    assert_eq!(report.groups[0].obligation_indices.len(), 4096);
    let over = make(4096, &format!("{many_duplicates} assume weak_fair(skip())"));
    assert_eq!(
        inspect_fairness_assumptions(&over, "S", "Progress", None, Some(u64::MAX))
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff,
    );
    let over = make(2049, "assume all c in Client: weak_fair(deliver(c, true))");
    assert_eq!(
        inspect_fairness_assumptions(&over, "S", "Progress", None, Some(u64::MAX))
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff,
    );
}

#[test]
fn bounds_long_identifiers_repeated_by_distinct_ground_rules() {
    let action = "a".repeat(8192);
    let make = |scope| {
        prepare(&format!(
            "model Bounded {{
               sig Client
               var done: Bool
               init {{ not done }}
               action {action}(c: Client) when false {{ done := true }}
               temporal Progress = always(true implies eventually(done))
               scenario S {{
                 scope Client = exactly {scope}
                 assume all c in Client: weak_fair({action}(c))
               }}
               check Progress in S
             }}",
        ))
        .unwrap()
    };
    let small = make(64);
    assert_eq!(
        inspect_fairness_assumptions(&small, "S", "Progress", None, None)
            .unwrap()
            .obligations
            .len(),
        64,
    );
    let large = make(150);
    assert_eq!(
        inspect_fairness_assumptions(&large, "S", "Progress", None, Some(u64::MAX))
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff,
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn flattened_provenance_matches_replay_grounding_at_every_inspection_budget(
        size in 1_usize..6,
        override_index in 0_usize..5,
        include_duplicates in any::<bool>(),
    ) {
        let names: Vec<_> = (0..size).map(|index| format!("c{index}")).collect();
        let reverse: Vec<_> = names.iter().rev().cloned().collect();
        let scenario = MODEL
            .replace("{a, b}", &format!("{{{}}}", names.join(", ")))
            .replace("{b, a}", &format!("{{{}}}", reverse.join(", ")))
            .replace("chosen = a", "chosen = c0")
            .replace("chosen = b", &format!("chosen = {}", names[override_index % size]));
        let scenario = if include_duplicates {
            scenario
        } else {
            scenario.replace("assume all c in Client: weak_fair(deliver(chosen))", "")
        };
        let document = prepare(&scenario).unwrap();
        let report = inspect_fairness_assumptions(&document, "Child", "Progress", None, None).unwrap();
        let ordinary = check(&document, "Child", "Progress", None).unwrap();
        let trace = encode_trace(&ordinary).unwrap();
        let replay = replay_with_fairness(&document, &trace, &ReplayOptions::default()).unwrap();
        let replay = replay.fairness.unwrap();
        let flattened: Vec<_> = report.groups.iter()
            .flat_map(|group| &group.obligation_indices)
            .map(|&index| {
                let rule = &report.obligations[index];
                (rule.kind, rule.action.as_str(), rule.arguments.as_slice())
            })
            .collect();
        let actual: Vec<_> = replay.rules.iter()
            .map(|rule| (rule.kind, rule.action.as_str(), rule.arguments.as_slice()))
            .collect();
        prop_assert_eq!(flattened, actual);
        for budget in 0..report.work {
            let error = inspect_fairness_assumptions(&document, "Child", "Progress", None, Some(budget)).unwrap_err();
            prop_assert_eq!(error.kind, DiagnosticKind::Cutoff);
        }
        let exact = inspect_fairness_assumptions(&document, "Child", "Progress", None, Some(report.work)).unwrap();
        prop_assert_eq!(report, exact);
        prop_assert_eq!(encode_trace(&check(&document, "Child", "Progress", None).unwrap()).unwrap(), trace);
    }
}
