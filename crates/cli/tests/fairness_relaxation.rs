use std::{fs, path::Path, process::Command};

use model_workbench::{
    CheckOptions, FairnessRelaxation, check_with_trigger_coverage, derive_fairness_relaxation,
    inspect_fairness_assumptions, prepare,
};

const MODEL: &str = r"
model Delivery {
  var ready: Bool
  var done: Bool
  init { not ready and not done }
  action toggle() when not done { ready := not ready }
  action deliver() when ready and not done { done := true }
  temporal Progress = always(true implies eventually(done))
  scenario Parent {
    assume weak_fair(toggle())
    assume Deliver: strong_fair(deliver())
    assume Duplicate: weak_fair(toggle())
  }
  scenario S extends Parent {}
  check Progress in S expect holds
}
";

fn run(path: &Path, args: &[&str], exit: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args(["fairness"])
        .arg(path)
        .args(["--scenario", "S", "--property", "Progress", "--relax"])
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
    stdout
}

#[test]
fn checks_each_relaxation_and_publishes_replayable_pairs_without_overwriting() {
    let fixture = tempfile::tempdir().unwrap();
    let model = fixture.path().join("fixture.model");
    fs::write(&model, MODEL).unwrap();
    let evidence = fixture.path().join("evidence");
    let args = ["--trace-dir", evidence.to_str().unwrap()];
    let report = run(&model, &args, 0);
    let lines: Vec<_> = report.lines().collect();
    assert!(lines[0].contains("combinations=untested"));
    assert!(lines[0].contains("labeled_assumptions=2 unlabeled_untested=1"));
    assert!(lines[1].contains("operation=baseline verdict=holds"));
    for (line, operation) in [(&lines[2], "weaken"), (&lines[3], "drop")] {
        assert!(line.contains(&format!("operation={operation} label=Deliver")));
        assert!(line.contains("unchanged_grounded_obligations=false verdict=violation"));
        assert!(
            line.contains("single_relaxation=violates_from_holding_baseline evidence=replayed")
        );
    }
    assert!(lines[4].contains(
        "operation=drop label=Duplicate unchanged_grounded_obligations=true verdict=holds"
    ));
    assert!(lines[5].contains("comparison=complete evidence=complete"));

    for ordinal in ["01", "02"] {
        let derived = evidence.join(format!("{ordinal}.model"));
        let trace = evidence.join(format!("{ordinal}.trace.json"));
        let bytes = fs::read(trace).unwrap();
        let document = prepare(&fs::read_to_string(derived).unwrap()).unwrap();
        assert!(model_workbench::replay(&document, &bytes, None).is_ok());
        assert!(model_workbench::replay(&prepare(MODEL).unwrap(), &bytes, None).is_err());
    }

    let conflict = fixture.path().join("conflict");
    fs::create_dir(&conflict).unwrap();
    let trace = conflict.join("01.trace.json");
    fs::write(&trace, "preserve old trace").unwrap();
    let report = run(&model, &["--trace-dir", conflict.to_str().unwrap()], 2);
    let failed = report.lines().nth(2).unwrap();
    assert!(failed.contains(" model="));
    assert!(failed.contains(" publication_error="));
    assert!(!failed.contains(" trace="));
    assert_eq!(fs::read_to_string(trace).unwrap(), "preserve old trace");
    assert!(conflict.join("01.model").is_file());
}

#[test]
fn distinguishes_check_cutoff_from_replay_cutoff_and_the_unstarted_suffix() {
    let fixture = tempfile::tempdir().unwrap();
    let model = fixture.path().join("fixture.model");
    fs::write(&model, MODEL).unwrap();
    let document = prepare(MODEL).unwrap();
    let pin = inspect_fairness_assumptions(&document, "S", "Progress", None, None)
        .unwrap()
        .instance;
    let derived = prepare(
        &derive_fairness_relaxation(
            &document,
            "S",
            "Progress",
            "Deliver",
            FairnessRelaxation::Weaken,
        )
        .unwrap()
        .source,
    )
    .unwrap();
    let check = |document| {
        check_with_trigger_coverage(
            document,
            "S",
            "Progress",
            Some(&pin),
            &CheckOptions::default(),
        )
        .work
    };
    let total = check(&document) + check(&derived);
    for (limit, status) in [
        (0, "operation=baseline verdict=unstarted"),
        (
            total - 1,
            "unchanged_grounded_obligations=false verdict=cutoff",
        ),
        (total, "evidence=unstarted"),
        (total + 1, "evidence=cutoff"),
    ] {
        let report = run(&model, &["--work-limit", &limit.to_string()], 3);
        assert!(report.contains(status), "{report}");
        assert!(report.contains(
            "operation=drop label=Duplicate unchanged_grounded_obligations=true verdict=unstarted"
        ));
        assert!(report.contains("budget_remaining=0"));
    }
}

#[test]
fn all_unlabeled_assumptions_leave_only_the_baseline_check() {
    let fixture = tempfile::tempdir().unwrap();
    let model = fixture.path().join("fixture.model");
    let source = MODEL
        .replace("assume Deliver: ", "assume ")
        .replace("assume Duplicate: ", "assume ");
    fs::write(&model, source).unwrap();
    let report = run(&model, &[], 0);
    let lines: Vec<_> = report.lines().collect();
    assert_eq!(lines.len(), 3, "{report}");
    assert!(lines[0].contains("labeled_assumptions=0 unlabeled_untested=3"));
    assert!(lines[1].contains("operation=baseline verdict=holds"));
    assert!(lines[2].contains("comparison=complete"));
}

#[test]
fn rejects_conflicting_modes_and_an_overfull_request() {
    let fixture = tempfile::tempdir().unwrap();
    let model = fixture.path().join("fixture.model");
    fs::write(&model, MODEL).unwrap();
    for extra in [
        &["--relax"][..],
        &["--scenario", "S"][..],
        &["--setting", "S=1"][..],
        &["--json"][..],
    ] {
        assert!(run(&model, extra, 2).is_empty());
    }
    let extra_groups: String = (0..32)
        .map(|index| format!("assume Extra{index}: strong_fair(deliver())\n"))
        .collect();
    let overfull = MODEL.replace("assume Deliver:", &format!("{extra_groups}assume Deliver:"));
    fs::write(&model, overfull).unwrap();
    assert!(run(&model, &[], 2).is_empty());
}

#[test]
fn relax_rejects_the_graph_reuse_policy() {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args([
            "fairness",
            "unused.model",
            "--scenario",
            "S",
            "--property",
            "Progress",
            "--relax",
            "--reuse-graph",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("--relax and --reuse-graph are mutually exclusive")
    );
}

#[test]
fn bundled_print_shop_identifies_which_assumptions_progress_needs() {
    const PRINT_SHOP: &str = include_str!("../../../examples/print-shop/print_shop.model");
    let original = prepare(PRINT_SHOP).unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let model = fixture.path().join("print.model");
    fs::write(&model, PRINT_SHOP).unwrap();
    let checks = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args(["--all", "--json"])
        .output()
        .unwrap();
    assert_eq!(checks.status.code(), Some(0), "{checks:?}");
    let checks: serde_json::Value = serde_json::from_slice(&checks.stdout).unwrap();
    let rows = checks["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert!(rows.iter().all(|row| row["result"]["judgement"] == "met"));
    let evidence = fixture.path().join("evidence");
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("fairness")
        .arg(&model)
        .args([
            "--scenario",
            "RoutineInspection",
            "--property",
            "AllOrdersPrinted",
            "--relax",
            "--trace-dir",
        ])
        .arg(&evidence)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = report.lines().collect();
    assert_eq!(lines.len(), 6, "{report}");
    assert!(lines[0].contains("labeled_assumptions=3 unlabeled_untested=0"));
    assert!(lines[1].contains("operation=baseline verdict=holds"));
    for (row, label, declared_in, verdict, artifact) in [
        (2, "Warmup", "ReadThrough", "violation", Some("01")),
        (3, "BellHandling", "ReadThrough", "holds", None),
        (
            4,
            "LedgerInspection",
            "RoutineInspection",
            "violation",
            Some("03"),
        ),
    ] {
        let line = lines[row];
        assert!(
            line.contains(&format!("operation=drop label={label} ")),
            "{line}"
        );
        assert!(line.contains(&format!("verdict={verdict} ")), "{line}");
        let drop = derive_fairness_relaxation(
            &original,
            "RoutineInspection",
            "AllOrdersPrinted",
            label,
            FairnessRelaxation::Drop,
        )
        .unwrap();
        assert_eq!(drop.declaring_scenario, declared_in);
        if let Some(ordinal) = artifact {
            let source = fs::read_to_string(evidence.join(format!("{ordinal}.model"))).unwrap();
            let trace = fs::read(evidence.join(format!("{ordinal}.trace.json"))).unwrap();
            assert_eq!(source, drop.source);
            let derived = prepare(&source).unwrap();
            assert!(model_workbench::replay(&original, &trace, None).is_err());
            let checked = model_workbench::replay(&derived, &trace, None).unwrap();
            assert_eq!(checked.selection.scenario, "RoutineInspection");
            assert_eq!(checked.selection.property, "AllOrdersPrinted");
        }
    }
    assert!(lines[5].contains("comparison=complete evidence=complete"));
}
