//! Independent policy controls for failures masked by individually redundant effects.

use std::{fs, process::Command};

use model_workbench::Value;

const MODEL: &str = include_str!("../../../examples/outcome-inventory/grouped_effects.model");

#[test]
fn grouping_preserves_typed_reads_and_fallback_targets() {
    let groups = |source| {
        let document = model_workbench::prepare(source).unwrap();
        model_workbench::conditional_effects(&document, "TryFirst", "NextCustomerServed").unwrap()
    };
    let original = groups(MODEL);
    assert_eq!(original.len(), 1);
    assert_eq!(&*original[0].action, "tryReplacement");
    assert_eq!(original[0].targets, ["serviceRecorded", "receiptIssued"]);

    // The same lowered read may be spelled with redundant parentheses.
    let parenthesized = MODEL.replacen("if keyFits then", "if (keyFits) then", 1);
    assert_eq!(groups(&parenthesized), original);

    let different_condition = MODEL.replace(
        "if keyFits then receiptIssued",
        "if keyPresent then receiptIssued",
    );
    assert!(groups(&different_condition).is_empty());
    let different_fallback = MODEL.replace("else receiptIssued", "else serviceRecorded");
    assert!(groups(&different_fallback).is_empty());
    let reordered = MODEL
        .replace(
            "if keyFits then serviceRecorded",
            "if keyFits and keyPresent then serviceRecorded",
        )
        .replace(
            "if keyFits then receiptIssued",
            "if keyPresent and keyFits then receiptIssued",
        );
    assert!(groups(&reordered).is_empty());

    let assignments = "    serviceRecorded := if keyFits then serviceRecorded or not loseServiceRecord else serviceRecorded\n    receiptIssued := if keyFits then receiptIssued or not loseReceipt else receiptIssued";
    let ordered = MODEL.replace(
        assignments,
        &assignments.lines().rev().collect::<Vec<_>>().join("\n"),
    );
    assert_ne!(ordered, MODEL);
    assert_eq!(groups(&ordered), original);
}

#[test]
fn either_effect_suffices_but_losing_both_can_block_service() {
    let workspace = tempfile::tempdir().unwrap();
    let source = workspace.path().join("effects.model");
    let traces = workspace.path().join("traces");
    fs::write(&source, MODEL).unwrap();
    let cli = || Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    let output = cli()
        .arg("check")
        .arg(&source)
        .args(["--all", "--work-limit", "200000", "--trace-dir"])
        .arg(&traces)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let document = model_workbench::prepare(MODEL).unwrap();
    let controls = [
        ("TryFirst", false, false, false),
        ("Flexible", true, false, false),
        ("TryLosesRecord", false, true, false),
        ("TryLosesReceipt", false, false, true),
        ("TryLosesBoth", false, true, true),
        ("FlexibleLosesRecord", true, true, false),
        ("FlexibleLosesReceipt", true, false, true),
        ("FlexibleLosesBoth", true, true, true),
    ];
    // Deferral can finish the first request, and otherwise the two durable
    // outcomes are redundant. If both outcomes are lost, the restrictive
    // policy has a fair key-receive and key-attempt cycle.
    for (scenario, defers, loses_service, loses_receipt) in controls {
        let inputs =
            model_workbench::select_query_inputs(&document, scenario, "NextCustomerServed")
                .unwrap();
        assert!(inputs.unbound_constants.is_empty());
        assert_eq!(inputs.selection.bindings.len(), 4);
        for (field, value) in [
            ("deferWithKey", defers),
            ("keyFits", true),
            ("loseServiceRecord", loses_service),
            ("loseReceipt", loses_receipt),
        ] {
            assert_eq!(
                model_workbench_protocol::state_field(&inputs.selection.bindings, field),
                Some(&Value::Bool(value)),
                "{scenario}.{field}"
            );
        }
        let verdict = if defers || !loses_service || !loses_receipt {
            "holds"
        } else {
            "violation"
        };
        assert!(
            text.contains(&format!(
                "NextCustomerServed in {scenario} verdict={verdict}"
            )),
            "{text}"
        );
    }
    let traces = fs::read_dir(traces)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    let [trace] = traces.as_slice() else {
        panic!("expected one saved violation: {traces:?}")
    };
    assert_eq!(
        trace.file_name().unwrap(),
        "TryLosesBoth-NextCustomerServed.trace.json"
    );
    let witness = model_workbench::replay(&document, &fs::read(trace).unwrap(), None).unwrap();
    assert_eq!(witness.selection.scenario, "TryLosesBoth");
    assert_eq!(
        model_workbench_protocol::state_field(&witness.instance.bindings, "keyFits"),
        Some(&Value::Bool(true))
    );
    let loop_start = witness.lasso.as_ref().unwrap().loop_start as usize;
    let states = &witness.witness;
    let mut previous = if loop_start == 0 {
        &states.initial
    } else {
        &states.steps[loop_start - 1].destination
    };
    let mut tried = false;
    for step in &states.steps[loop_start..] {
        if step.action == "tryReplacement" {
            let flag = model_workbench_protocol::state_field;
            assert_eq!(flag(previous, "keyPresent"), Some(&Value::Bool(true)));
            for name in [
                "keyPresent",
                "serviceRecorded",
                "receiptIssued",
                "nextServed",
            ] {
                assert_eq!(
                    flag(&step.destination, name),
                    Some(&Value::Bool(false)),
                    "{name}"
                );
            }
            tried = true;
        }
        previous = &step.destination;
    }
    assert!(
        tried,
        "the repeating execution must try and consume a fitting key"
    );

    let replay = cli()
        .arg("replay")
        .arg(&source)
        .arg(trace)
        .arg("--explain-fairness")
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");
    let text = String::from_utf8(replay.stdout).unwrap();
    for evidence in [
        "verdict=valid-replay",
        "lasso",
        "receiveReplacement()",
        "tryReplacement()",
    ] {
        assert!(text.contains(evidence), "{text}");
    }
    assert!(
        text.lines()
            .any(|line| line.contains("kind=weak action=deferRequest()")
                && line.contains("reason=not-continuously-enabled")),
        "{text}"
    );
}
