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
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("cannot be used with"), "{diagnostic}");
    assert!(
        diagnostic.contains("--relax") && diagnostic.contains("--reuse-graph"),
        "{diagnostic}"
    );
}

#[test]
fn bundled_print_shop_identifies_which_assumptions_progress_needs() {
    const PRINT_SHOP: &str = include_str!("../../../examples/print-shop/print_shop.model");
    let receipt = gateway(5_000_000);
    assert_eq!(receipt["source_sha256"], digest(PRINT_SHOP.as_bytes()));
    assert_eq!(
        receipt["rows"][0]["assessment"]["result"]["verdict"],
        "holds"
    );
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
        let item = &receipt["rows"][row - 1];
        assert_eq!(item["edit"]["label"], label);
        assert_eq!(item["assessment"]["result"]["verdict"], verdict);
        assert!(line.contains(&format!(" work={} ", item["work"].as_str().unwrap())));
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
            assert_eq!(
                item["assessment"]["source_sha256"],
                digest(source.as_bytes())
            );
            assert_eq!(
                item["assessment"]["result"]["replay"]["trace_sha256"],
                digest(&trace)
            );
            let derived = prepare(&source).unwrap();
            assert!(model_workbench::replay(&original, &trace, None).is_err());
            let checked = model_workbench::replay(&derived, &trace, None).unwrap();
            assert_eq!(checked.selection.scenario, "RoutineInspection");
            assert_eq!(checked.selection.property, "AllOrdersPrinted");
        }
    }
    assert!(lines[5].contains("comparison=complete evidence=complete"));
}

fn gateway(limit: u64) -> serde_json::Value {
    let request = serde_json::json!({
        "operation":"relax_fairness",
        "source":include_str!("../../../examples/print-shop/print_shop.model"),
        "scenario":"RoutineInspection", "property":"AllOrdersPrinted", "work_limit":limit.to_string()
    });
    let output = model_workbench::wire::execute_json(&request.to_string());
    let mut value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["report"]["kind"], "fairness_relaxation_v1", "{value}");
    let report = value["report"]["relaxation"].take();
    let decoded = model_workbench_protocol::fairness::relaxation::Report::decode(
        &serde_json::to_vec(&report).unwrap(),
    )
    .unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), report);
    report
}

#[test]
fn relaxation_receipts_preserve_replay_boundaries_and_reject_mutations() {
    use model_workbench_protocol::fairness::relaxation::Report;
    use serde_json::json;
    let schema =
        serde_json::from_str(include_str!("../../../schemas/fairness-relaxation-v1.json")).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let full = gateway(5_000_000);
    let cost = |value: &serde_json::Value| value.as_str().unwrap().parse::<u64>().unwrap();
    let total = cost(&full["check_work"]) + cost(&full["verified_replay_work"]);
    let exact = gateway(total);
    assert_eq!(exact["remaining"], "0");
    assert_eq!(exact["rows"], full["rows"]);
    let short = gateway(total - 1);
    assert_eq!(short["comparison"], "complete");
    assert_eq!(short["evidence"], "partial");
    assert_eq!(
        short["rows"][3]["assessment"]["result"]["replay"]["status"],
        "failed"
    );
    let early = gateway(1);
    assert_eq!(early["comparison"], "partial");
    let zero = gateway(0);
    assert_eq!(zero["comparison"], "partial");
    assert!(
        zero["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["assessment"]["status"] == "unstarted")
    );
    for value in [&full, &exact, &short, &zero] {
        validator.validate(value).unwrap();
    }
    let mut accepted = Vec::new();
    for (pointer, total) in [
        (
            "/rows/1/assessment/result/replay/verified_work",
            "verified_replay_work",
        ),
        ("/rows/0/work", "check_work"),
    ] {
        let mut free = full.clone();
        let saved = cost(full.pointer(pointer).unwrap());
        *free.pointer_mut(pointer).unwrap() = json!("0");
        free[total] = json!((cost(&full[total]) - saved).to_string());
        free["remaining"] = json!((cost(&full["remaining"]) + saved).to_string());
        if Report::decode(&serde_json::to_vec(&free).unwrap()).is_ok() {
            accepted.push(pointer);
        }
    }
    for (pointer, bad) in [
        (
            "/rows/0/assessment/trigger_coverage/responses/0/no_trigger",
            json!(u64::MAX.to_string()),
        ),
        (
            "/rows/1/assessment/trigger_coverage/exhaustive",
            json!(true),
        ),
        (
            "/rows/1/assessment/trigger_coverage/initialized_instances",
            json!("2"),
        ),
        (
            "/rows/1/assessment/trigger_coverage/responses/0/pending_seeds",
            json!("0"),
        ),
        ("/rows/1/assessment/trigger_coverage/responses", json!([])),
        (
            "/rows/0/assessment/trigger_coverage",
            json!({"status":"not_applicable"}),
        ),
        ("/rows/1/edit/unchanged_grounded_obligations", json!(true)),
        (
            "/rows/3/assessment/source_sha256",
            full["rows"][1]["assessment"]["source_sha256"].clone(),
        ),
        (
            "/rows/3/assessment/result/replay/trace_sha256",
            full["rows"][1]["assessment"]["result"]["replay"]["trace_sha256"].clone(),
        ),
        ("/rules/0", json!(["Warmup", "weak"])),
        ("/rows/2/edit/label", json!("Warmup")),
        (
            "/rows/1/assessment/source_sha256",
            full["source_sha256"].clone(),
        ),
        ("/verified_replay_work", json!("0")),
        ("/work_limit", json!("18446744073709551616")),
        (
            "/rows/1/assessment/result/replay/verified_work",
            json!("18446744073709551615"),
        ),
        ("/combinations_tested", json!(true)),
        ("/rows/2/assessment/result/verdict", json!("violation")),
    ] {
        let mut altered = full.clone();
        *altered.pointer_mut(pointer).unwrap() = bad;
        if Report::decode(&serde_json::to_vec(&altered).unwrap()).is_ok() {
            accepted.push(pointer);
        }
    }
    assert!(accepted.is_empty(), "accepted altered fields {accepted:?}");
    let duplicate = format!(r#"{{"remaining":"0",{}"#, &full.to_string()[1..]);
    assert!(Report::decode(duplicate.as_bytes()).is_err());
}

#[test]
fn a_fair_loop_cannot_disappear_when_the_same_rule_is_dropped() {
    use model_workbench_protocol::fairness::relaxation::Report;
    use serde_json::json;
    let request = json!({
        "operation":"relax_fairness","work_limit":"100000",
        "scenario":"Original","property":"Progress",
        "source":r"model Delivery {
            var done: Bool
            init { not done }
            action finish() when not done { done := true }
            temporal Progress = always(true implies eventually(done))
            scenario Original { assume Finish: strong_fair(finish()) }
            check Progress in Original
        }"
    });
    let output = model_workbench::wire::execute_json(&request.to_string());
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    let report = &value["report"]["relaxation"];
    let valid = |r: &serde_json::Value| Report::decode(&serde_json::to_vec(r).unwrap()).is_ok();
    assert!(valid(report), "{output}");
    assert_eq!(
        report["rows"][1]["assessment"]["result"]["verdict"],
        "holds"
    );
    assert_eq!(
        report["rows"][2]["assessment"]["result"]["verdict"],
        "violation"
    );
    let mut reversed = report.clone();
    for field in ["assessment", "work"] {
        reversed["rows"][1][field] = report["rows"][2][field].clone();
        reversed["rows"][2][field] = report["rows"][1][field].clone();
    }
    assert!(!valid(&reversed));
    let mut inconsistent = report.clone();
    inconsistent["rows"][1]["edit"]["unchanged_grounded_obligations"] = json!(true);
    assert!(!valid(&inconsistent));
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(12))]
    #[test]
    fn partial_walks_never_change_a_completed_verdict(fraction in 0_u64..=1000) {
        static FULL: std::sync::LazyLock<serde_json::Value> =
            std::sync::LazyLock::new(|| gateway(5_000_000));
        let full = &*FULL;
        let required=5_000_000-full["remaining"].as_str().unwrap().parse::<u64>().unwrap();
        let partial=gateway(required*fraction/1000);
        for (index,row) in partial["rows"].as_array().unwrap().iter().enumerate() {
            let original=&full["rows"][index];
            proptest::prop_assert_eq!(&row["edit"], &original["edit"]);
            let verdict=&row["assessment"]["result"]["verdict"];
            if verdict=="holds" || verdict=="violation" {
                proptest::prop_assert_eq!(verdict, &original["assessment"]["result"]["verdict"]);
                proptest::prop_assert_eq!(&row["work"],&original["work"]);
                proptest::prop_assert_eq!(&row["assessment"]["source_sha256"],&original["assessment"]["source_sha256"]);
            }
        }
    }
}

#[path = "fairness_relaxation/inspection_budget.rs"]
mod inspection_budget;
#[path = "fairness_relaxation/selected.rs"]
mod selected;

fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
