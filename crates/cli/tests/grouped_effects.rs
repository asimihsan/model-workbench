//! Independent policy controls for failures masked by individually redundant effects.

use std::{fs, path::Path, process::Command};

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
fn automatic_mutations_match_the_independent_policy_table_and_publish_replay() {
    let workspace = tempfile::tempdir().unwrap();
    let source = workspace.path().join("effects.model");
    let traces = workspace.path().join("nested").join("traces");
    fs::write(&source, MODEL).unwrap();
    let request = || {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
        cli.arg("sensitivity").arg(&source).args([
            "--scenario",
            "TryFirst",
            "--scenario",
            "Flexible",
            "--property",
            "NextCustomerServed",
            "--mutate-effects",
            "--cell-work-limit",
            "200000",
            "--json",
        ]);
        cli
    };
    let output = request()
        .args(["--jobs", "4"])
        .arg("--trace-dir")
        .arg(&traces)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/effect-sensitivity/v1");
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    let schema =
        serde_json::to_value(model_workbench_protocol::sensitivity::effect_suppression_schema())
            .unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let selector = jsonschema::draft202012::new(&schema).unwrap();
    assert!(!selector.is_valid(&serde_json::json!({
        "action": "tryReplacement", "targets": "receiptIssued"
    })));
    let document = model_workbench::prepare(MODEL).unwrap();
    let targets = [
        serde_json::Value::Null,
        serde_json::json!(["serviceRecorded"]),
        serde_json::json!(["receiptIssued"]),
        serde_json::json!(["serviceRecorded", "receiptIssued"]),
    ];
    for (row_index, row) in rows.iter().enumerate() {
        let restrictive = row_index >= 4;
        let scenario = if restrictive { "TryFirst" } else { "Flexible" };
        let mutation = row_index % 4;
        let identity = &row["identity"];
        assert_eq!(identity["scenario"], scenario);
        assert_eq!(identity["effect_suppression"]["targets"], targets[mutation]);
        if mutation != 0 {
            assert!(selector.is_valid(&identity["effect_suppression"]));
        }
        let expected = if restrictive && mutation == 3 {
            "violation"
        } else {
            "holds"
        };
        assert_eq!(row["cells"][0]["status"], expected, "{row}");
        let identity = serde_json::from_value(identity.clone()).unwrap();
        let derived = model_workbench::recreate_rule_setting(&document, &identity).unwrap();
        assert!(derived.source.contains("keyPresent := false"));
        if expected == "violation" {
            let evidence = &row["cells"][0]["evidence"];
            assert_eq!(evidence["status"], "verified");
            let published_model =
                fs::read_to_string(traces.join(evidence["model_file"].as_str().unwrap())).unwrap();
            assert_eq!(published_model, derived.source);
            let trace = fs::read(traces.join(evidence["trace_file"].as_str().unwrap())).unwrap();
            assert!(model_workbench::replay(&document, &trace, None).is_err());
            let replay = model_workbench::replay(&derived.document, &trace, None).unwrap();
            let start = replay.lasso.unwrap().loop_start as usize;
            let tried = replay.witness.steps[start..]
                .iter()
                .find(|step| step.action == "tryReplacement")
                .unwrap();
            for target in [
                "keyPresent",
                "serviceRecorded",
                "receiptIssued",
                "nextServed",
            ] {
                assert_eq!(
                    model_workbench_protocol::state_field(&tried.destination, target),
                    Some(&Value::Bool(false))
                );
            }
            let mut corrupt = identity.clone();
            corrupt
                .effect_suppression
                .as_mut()
                .unwrap()
                .targets
                .reverse();
            assert!(model_workbench::recreate_rule_setting(&document, &corrupt).is_err());
        }
    }
    let exhausted = request()
        .args(["--work-limit", "0", "--jobs", "2"])
        .output()
        .unwrap();
    assert_eq!(exhausted.status.code(), Some(3), "{exhausted:?}");
    let exhausted: serde_json::Value = serde_json::from_slice(&exhausted.stdout).unwrap();
    assert!(
        exhausted["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["cells"][0]["status"] == "unstarted")
    );

    let conflicting = request().args(["--events", "keyFits"]).output().unwrap();
    assert_eq!(conflicting.status.code(), Some(2), "{conflicting:?}");

    let sequential = request().output().unwrap();
    let concurrent = request().args(["--jobs", "4"]).output().unwrap();
    assert_eq!(sequential.status.code(), Some(1));
    assert_eq!(concurrent.status, sequential.status);
    assert_eq!(concurrent.stdout, sequential.stdout);
}

#[test]
fn printed_counterexample_paths_replay_the_documented_joint_loss() {
    let workspace = tempfile::tempdir().unwrap();
    let source = workspace.path().join("effects.model");
    fs::write(&source, MODEL).unwrap();
    let cli = || Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    let output = cli()
        .current_dir(workspace.path())
        .args([
            "sensitivity",
            "effects.model",
            "--scenario",
            "TryFirst",
            "--scenario",
            "Flexible",
            "--property",
            "NextCustomerServed",
            "--mutate-effects",
            "--trace-dir",
            "effect-traces",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let traces = Path::new("effect-traces");
    let model = format!("Model {:?}", traces.join("007.model"));
    let trace = format!("Trace {:?}", traces.join("007-000.trace.json"));
    for expected in [
        "TryFirst\ttryReplacement: serviceRecorded, receiptIssued\tViolation",
        "Flexible\ttryReplacement: serviceRecorded, receiptIssued\tHolds",
        &model,
        &trace,
    ] {
        assert!(text.contains(expected), "{text}");
    }
    let replay = cli()
        .current_dir(workspace.path())
        .args([
            "replay",
            "effect-traces/007.model",
            "effect-traces/007-000.trace.json",
            "--explain-fairness",
        ])
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");
    let text = String::from_utf8(replay.stdout).unwrap();
    for expected in ["valid-replay", "tryReplacement()", "deferRequest()"] {
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn effect_loss_preserves_errors_on_the_original_success_branch() {
    let source = MODEL
        .replace(
            "  var serviceRecorded",
            "  const Items: Seq<Bool, 1>\n  var serviceRecorded",
        )
        .replace(
            "    bind keyFits = true",
            "    bind keyFits = true\n    bind Items = []",
        )
        .replace("serviceRecorded or not loseServiceRecord", "head(Items)");
    let document = model_workbench::prepare(&source).unwrap();
    let checked = model_workbench::compare_effect_suppressions(
        &document,
        &["TryFirst"],
        &["NextCustomerServed"],
        model_workbench::RuleSensitivityOptions::default().into(),
    )
    .unwrap();
    assert_eq!(checked.rows.len(), 4);
    for row in &checked.rows {
        let result = &row.cells[0].check.as_ref().unwrap().result;
        assert!(
            result.as_ref().unwrap_err().message.contains("EmptyHead"),
            "{result:?}"
        );
    }
}

#[test]
fn mutation_preserves_assignment_boundaries_without_whitespace() {
    let source = MODEL.replace(
        "else serviceRecorded\n    receiptIssued :=",
        "else (serviceRecorded)receiptIssued :=",
    );
    assert_ne!(source, MODEL);
    let document = model_workbench::prepare(&source).unwrap();
    let checked = model_workbench::compare_effect_suppressions(
        &document,
        &["TryFirst"],
        &["NextCustomerServed"],
        model_workbench::RuleSensitivityOptions::default().into(),
    )
    .unwrap();
    assert_eq!(checked.rows.len(), 4);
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
