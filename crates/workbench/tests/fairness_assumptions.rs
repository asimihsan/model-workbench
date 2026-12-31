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

#[test]
fn labels_identify_grounded_groups_without_changing_temporal_checks() {
    let labeled_source = MODEL
        .replace(
            "assume all c in Client: weak_fair(deliver(c))",
            "assume Deliver: all c in Client: weak_fair(deliver(c))",
        )
        .replace(
            "assume strong_fair(deliver(chosen))",
            "assume Priority: strong_fair(deliver(chosen))",
        );
    let labeled = prepare(&labeled_source).unwrap();
    let unlabeled = prepare(MODEL).unwrap();
    let original =
        inspect_fairness_assumptions(&unlabeled, "Child", "Progress", None, None).unwrap();
    let labeled_report =
        inspect_fairness_assumptions(&labeled, "Child", "Progress", None, None).unwrap();
    assert_ne!(labeled_report.source_sha256, original.source_sha256);
    assert_eq!(labeled_report.obligations, original.obligations);
    assert_eq!(labeled_report.work, original.work);
    assert_eq!(
        labeled_report
            .groups
            .iter()
            .map(|group| group.label())
            .collect::<Vec<_>>(),
        [Some("Deliver"), None, None, Some("Priority"), None],
    );
    assert_eq!(
        &labeled_source[labeled_report.groups[0].span.clone()],
        "assume Deliver: all c in Client: weak_fair(deliver(c))",
    );
    for (a, b) in labeled_report.groups.iter().zip(&original.groups) {
        assert_eq!(a.obligation_indices, b.obligation_indices);
    }

    let full = check(&unlabeled, "Child", "Progress", None).unwrap();
    for budget in 0..=full.stats.work {
        let a = check(&unlabeled, "Child", "Progress", Some(budget)).unwrap();
        let b = check(&labeled, "Child", "Progress", Some(budget)).unwrap();
        assert_eq!(a.outcome, b.outcome);
        assert_eq!(a.stats, b.stats);
        assert_eq!(a.witness, b.witness);
        assert_eq!(a.lasso, b.lasso);
    }
    let result = check(&labeled, "Child", "Progress", None).unwrap();
    let trace = encode_trace(&result).unwrap();
    let replayed = model_workbench::replay(&labeled, &trace, None).unwrap();
    assert_eq!(Some(replayed.witness), result.witness);
    assert_eq!(replayed.lasso, result.lasso);
    assert_eq!(
        model_workbench::replay(&unlabeled, &trace, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay,
    );
}

#[test]
fn rejects_duplicate_labels_on_one_lineage_but_allows_reuse_in_siblings() {
    let base = MODEL.replace(
        "assume all c in Client: weak_fair(deliver(c))",
        "assume Deliver: all c in Client: weak_fair(deliver(c))",
    );
    for duplicate in [
        base.replace(
            "assume all x in Empty: weak_fair(deliver(chosen))",
            "assume Deliver: all x in Empty: weak_fair(deliver(chosen))",
        ),
        base.replace(
            "assume strong_fair(deliver(chosen))",
            "assume Deliver: strong_fair(deliver(chosen))",
        ),
    ] {
        let document = prepare(&duplicate).unwrap();
        let error = check(&document, "Child", "Progress", None).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input);
        assert!(
            error
                .message
                .contains("duplicate fairness assumption label Deliver")
        );
        let span = error.span.unwrap();
        assert_eq!(&duplicate[span.clone()], "Deliver");
        assert_eq!(span.start, duplicate.rfind("Deliver:").unwrap());
        assert!(check(&document, "Child", "Safe", None).is_ok());
    }

    let disjoint = MODEL
        .replace(
            "  check Progress in Child",
            concat!(
                "  scenario Peer extends Base { assume Same: weak_fair(retry(chosen)) }\n",
                "  check Progress in Peer\n",
                "  check Progress in Child",
            ),
        )
        .replace(
            "assume strong_fair(deliver(chosen))",
            "assume Same: strong_fair(deliver(chosen))",
        );
    let document = prepare(&disjoint).unwrap();
    for scenario in ["Child", "Peer"] {
        let report =
            inspect_fairness_assumptions(&document, scenario, "Progress", None, None).unwrap();
        assert_eq!(
            report
                .groups
                .iter()
                .filter(|group| group.label() == Some("Same"))
                .count(),
            1,
        );
    }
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
        let request = serde_json::json!({"operation":"inspect_fairness","source":scenario,
            "scenario":"Child","property":"Progress","work_limit":report.work.to_string()});
        let reply: serde_json::Value = serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string())).unwrap();
        let groups = reply["report"]["assumptions"]["groups"].as_array().unwrap();
        let indices: Vec<_> = groups.iter().flat_map(|group| group["obligation_indices"].as_array().unwrap())
            .map(|v| v.as_u64().unwrap() as usize).collect();
        prop_assert_eq!(indices.len(), replay.rules.len());
        for (index, rule) in indices.into_iter().zip(&replay.rules) {
            let actual = &reply["report"]["assumptions"]["obligations"][index];
            prop_assert_eq!(&actual["action"], &rule.action);
            prop_assert_eq!(&actual["arguments"], &serde_json::json!(rule.arguments));
            prop_assert_eq!(&actual["strength"], if rule.kind == FairnessKind::Strong {"strong"} else {"weak"});
        }
        prop_assert_eq!(report, exact);
        prop_assert_eq!(encode_trace(&check(&document, "Child", "Progress", None).unwrap()).unwrap(), trace);
    }
}

#[test]
fn wire_inspection_preserves_grounding_and_rejects_partial_answers() {
    use serde_json::{Value as Json, json};
    let mut session = model_workbench::wire::Session::default();
    let source = MODEL.replace('\n', "\r\n");
    let mut input = json!({"operation":"inspect_fairness","source":source,
        "scenario":"Child","property":"Progress","work_limit":"5000000"});
    let mut inspect = |input: &Json| -> Json {
        let raw = session.execute_json(&input.to_string());
        let reply: Json = serde_json::from_str(&raw).unwrap();
        assert_eq!(session.presentation_sha256().is_some(), reply["ok"] == true);
        reply
    };
    let reply = inspect(&input);
    assert_eq!(reply["ok"], true, "{reply}");
    let report = &reply["report"];
    assert_eq!(report["kind"], "fairness_assumptions_v1");
    let groups = &report["assumptions"]["groups"];
    assert_eq!(groups[0]["declaring_scenario"], "Base");
    assert_eq!(groups[1]["obligation_indices"], json!([]));
    assert_eq!(groups[2]["obligation_indices"], json!([0, 0]));
    let span = &groups[0]["span"];
    let byte = |key: &str| span[key].as_str().unwrap().parse::<usize>().unwrap();
    assert_eq!(
        &source[byte("start")..byte("end")],
        "assume all c in Client: weak_fair(deliver(c))"
    );
    let work: u64 = report["assumptions"]["work"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    input["work_limit"] = json!(work.to_string());
    assert_eq!(
        inspect(&input)["report"]["assumptions"],
        report["assumptions"]
    );
    input["work_limit"] = json!((work - 1).to_string());
    let cutoff = inspect(&input);
    assert_eq!(cutoff["error"]["kind"], "cutoff");
    assert!(cutoff.get("report").is_none());
    input["instance"] = Json::Null;
    assert_eq!(inspect(&input)["error"]["kind"], "input");
}
