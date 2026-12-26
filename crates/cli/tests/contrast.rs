use std::{fs, path::Path, process::Command};

use model_workbench::{ContrastStage, assess_fairness_contrast, prepare};

#[path = "../../workbench/examples/fairness_fixture/mod.rs"]
mod fixture;

fn invoke(
    source: &str,
    property: &str,
    baseline: &str,
    alternative: &str,
    extra: &[&str],
    exit: i32,
) -> String {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("input.model");
    fs::write(&model, source).unwrap();
    let output = execute(&model, property, baseline, alternative, extra);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

fn execute(
    model: &Path,
    property: &str,
    baseline: &str,
    alternative: &str,
    extra: &[&str],
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("contrast")
        .arg(model)
        .args([
            "--property",
            property,
            "--baseline",
            baseline,
            "--alternative",
            alternative,
        ])
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn fair_lock_reports_a_typed_blocker_and_the_independent_hold() {
    let property = "NoStarvation";
    let excluded = invoke(fixture::FAIR_LOCK, property, "Weak", "Strong", &[], 0);
    assert!(excluded.contains("baseline verdict=violation"));
    assert!(excluded.contains("assessment=excluded"));
    assert!(excluded.contains("blocker strong_fair(acquire(c="));
    assert!(excluded.contains("occurrences=0"));
    assert_eq!(excluded.matches("assumption_change=strength").count(), 2);
    assert_eq!(excluded.matches("\nblocker ").count(), 1);
    assert!(excluded.contains("alternative verdict=holds states=8 named_edges=14"));

    let survives = invoke(
        fixture::FAIR_LOCK,
        property,
        "Weak",
        "Weak",
        &["--mode", "fairness"],
        0,
    );
    assert!(survives.contains("assessment=survives"));
    assert!(
        survives
            .lines()
            .any(|line| line.starts_with("alternative verdict=violation")
                && line.ends_with("replay=verified"))
    );
    let reversed = invoke(fixture::FAIR_LOCK, property, "Strong", "Weak", &[], 0);
    assert!(reversed.contains("assessment=no_baseline_violation"));
    assert!(reversed.contains("alternative verdict=violation"));
}

#[test]
fn new_obligations_and_separate_failures_appear_in_the_report() {
    let recipe = include_str!("../../../examples/recipe-labels/recipe_labels.model");
    let out = invoke(
        recipe,
        "BufferedLabelAppears",
        "BufferLabel",
        "RecipeArrives",
        &[],
        0,
    );
    assert!(out.contains("blocker weak_fair(receiveEdition())"));
    assert!(out.contains("alternative verdict=holds"));
    let (shop, _) = fixture::print_shop();
    for (alt, verdict) in [
        ("SensitivityGround1", "violation"),
        ("SensitivityGround9", "holds"),
    ] {
        let out = invoke(
            &shop,
            fixture::PRINT_PROPERTY,
            "SensitivityGround0",
            alt,
            &[],
            0,
        );
        assert!(out.contains(&format!("alternative verdict={verdict}")));
        if verdict == "violation" {
            assert!(
                out.lines()
                    .any(|line| line.starts_with("alternative verdict=violation")
                        && line.ends_with("replay=verified"))
            );
        }
    }
}

#[test]
fn cutoff_keeps_completed_assessment_and_unverified_alternative_result_separate() {
    let doc = prepare(fixture::FAIR_LOCK).unwrap();
    let property = "NoStarvation";
    let report = assess_fairness_contrast(&doc, property, "Weak", "Weak", None).unwrap();
    for (end_stage, expected) in [
        (ContrastStage::Assessment, "alternative check=unstarted"),
        (ContrastStage::AlternativeCheck, "replay=unverified"),
    ] {
        let mut limit = 0;
        for stage in &report.stages {
            limit += stage.charged.unwrap();
            if stage.stage == end_stage {
                break;
            }
        }
        let limit = limit.to_string();
        let out = invoke(
            fixture::FAIR_LOCK,
            property,
            "Weak",
            "Weak",
            &["--work-limit", &limit],
            3,
        );
        assert!(out.contains("assessment=survives"));
        assert!(out.contains(expected));
        assert_eq!(out.matches("lasso trigger=").count(), 1);
        assert!(out.contains("status=cutoff"));
    }
    let limit = (report.work - 1).to_string();
    let out = invoke(
        fixture::FAIR_LOCK,
        property,
        "Weak",
        "Weak",
        &["--work-limit", &limit],
        3,
    );
    assert!(out.contains("assessment=survives"));
    assert!(out.contains("alternative verdict=violation"));
    assert!(out.contains("replay=unverified"));
    assert!(out.contains("stage=alternative_replay work=unknown"));
    assert!(out.contains("status=cutoff work_lower_bound="));
    assert_eq!(out.matches("lasso trigger=").count(), 1);
}

#[test]
fn invalid_requests_cannot_start_comparison() {
    for extra in [
        &["--baseline", "Weak"][..],
        &["--alternative", "Strong"],
        &["--property", "NoStarvation"],
        &["--mode", "behavior"],
        &["--mode", "fairness", "--mode", "fairness"],
        &["--work-limit", "-1"],
    ] {
        let out = invoke(
            fixture::FAIR_LOCK,
            "NoStarvation",
            "Weak",
            "Strong",
            extra,
            2,
        );
        assert!(out.is_empty());
    }
}

#[test]
fn blocker_provenance_reports_duplicate_origins_and_keeps_both_strengths() {
    let source = r"
model Delivery {
  sig Client
  var done: Bool
  init { not done }
  action deliver(c: Client) when not done { done := true }
  temporal Progress = always(true implies eventually(done))
  scenario Base { scope Client = {a, b} }
  scenario Parent extends Base {
    // β precedes the directive so the span must count bytes.
    assume Original: weak_fair(deliver(a))
  }
  scenario Child extends Parent {
    assume Copies: all c in Client: weak_fair(deliver(a))
    assume Required: strong_fair(deliver(a))
  }
  check Progress in Base
  check Progress in Parent
  check Progress in Child
}
";
    let output = invoke(source, "Progress", "Base", "Child", &[], 0);
    assert_eq!(output.matches("\nblocker ").count(), 2);
    for (scenario, label, directive, occurrences) in [
        (
            "Parent",
            "Original",
            "assume Original: weak_fair(deliver(a))",
            1,
        ),
        (
            "Child",
            "Copies",
            "assume Copies: all c in Client: weak_fair(deliver(a))",
            2,
        ),
        (
            "Child",
            "Required",
            "assume Required: strong_fair(deliver(a))",
            1,
        ),
    ] {
        let start = source.find(directive).unwrap();
        let end = start + directive.len();
        assert!(output.contains(&format!(
            "origin scenario={scenario:?} label={label:?} bytes={start}..{end} occurrences={occurrences}"
        )));
    }
    let added = invoke(source, "Progress", "Parent", "Child", &[], 0);
    assert!(added.contains("assumption_change=added rule=strong_fair(deliver(c=a))"));
    assert!(!added.contains("assumption_change=strength"));
    let removed = invoke(source, "Progress", "Child", "Base", &[], 0);
    assert!(removed.contains("assumption_change=removed rule=strong_fair(deliver(c=a))"));
    assert!(removed.contains("assumption_change=removed rule=weak_fair(deliver(c=a))"));
}

#[test]
fn one_saved_instance_pins_both_scenarios() {
    let source = r"
model Delivery {
  const on: Bool
  var done: Bool
  init { not done }
  action deliver() when on and not done { done := true }
  temporal Progress = always(not done implies eventually(done))
  scenario Fixed { bind on = true }
  scenario Free {}
  scenario Fair extends Fixed { assume weak_fair(deliver()) }
  check Progress in Fixed
  check Progress in Free
  check Progress in Fair expect violation
}
";
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("delivery.model");
    let pin = directory.path().join("instance.json");
    let doc = prepare(source).unwrap();
    let checked = model_workbench::check(&doc, "Fixed", "Progress", None).unwrap();
    fs::write(&model, source).unwrap();
    fs::write(&pin, model_workbench::encode_instance(&checked).unwrap()).unwrap();
    let output = execute(
        &model,
        "Progress",
        "Free",
        "Fair",
        &["--instance", pin.to_str().unwrap()],
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("instance on=true"));
    assert!(text.contains("assessment=excluded"));
    assert!(text.contains("alternative verdict=holds"));
    assert!(!text.contains("expect="));
}

#[test]
fn supplied_baseline_uses_the_saved_lasso_and_reports_unverified_cutoff() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("input.model");
    let trace = directory.path().join("selected.trace.json");
    fs::write(&model, fixture::FAIR_LOCK).unwrap();
    let document = prepare(fixture::FAIR_LOCK).unwrap();
    let property = "NoStarvation";
    let check = model_workbench::check(&document, "Weak", property, None).unwrap();
    fs::write(&trace, model_workbench::encode_trace(&check).unwrap()).unwrap();
    let path = trace.to_str().unwrap();

    let complete = execute(
        &model,
        property,
        "Weak",
        "Strong",
        &["--baseline-trace", path],
    );
    assert_eq!(complete.status.code(), Some(0), "{complete:?}");
    let stdout = String::from_utf8(complete.stdout).unwrap();
    assert!(stdout.contains("baseline origin=supplied verdict=violation replay=verified"));
    assert!(stdout.contains("alternative verdict=holds"));
    assert!(!stdout.contains("baseline verdict=violation states="));

    let json = execute(
        &model,
        property,
        "Weak",
        "Strong",
        &["--baseline-trace", path, "--json"],
    );
    assert_eq!(json.status.code(), Some(0), "{json:?}");
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(report["baseline"]["origin"], "supplied");
    assert!(report["baseline"]["result"].is_null());
    assert_eq!(report["stages"][0]["status"], "not_applicable");
    assert_eq!(report["stages"][1]["name"], "baseline_replay");
    assert_eq!(report["stages"][1]["status"], "verified");
    assert_eq!(report["alternative"]["result"]["verdict"], "holds");

    let cutoff = execute(
        &model,
        property,
        "Weak",
        "Strong",
        &["--baseline-trace", path, "--work-limit", "0"],
    );
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    let stdout = String::from_utf8(cutoff.stdout).unwrap();
    assert!(stdout.contains("baseline origin=supplied replay=unverified"));
    assert!(stdout.contains("alternative check=unstarted"));
}

#[test]
fn json_contrast_keeps_completed_evidence_at_budget_boundaries() {
    let source = fixture::FAIR_LOCK;
    let property = "NoStarvation";
    let document = prepare(source).unwrap();
    let full = |alternative| {
        let text = invoke(source, property, "Weak", alternative, &["--json"], 0);
        assert_eq!(
            text,
            invoke(source, property, "Weak", alternative, &["--json"], 0)
        );
        serde_json::from_str::<serde_json::Value>(&text).unwrap()
    };
    let through = |alternative, stage| {
        let report =
            assess_fairness_contrast(&document, property, "Weak", alternative, None).unwrap();
        let end = report
            .stages
            .iter()
            .position(|row| row.stage == stage)
            .unwrap();
        report.stages[..=end]
            .iter()
            .map(|row| row.charged.unwrap())
            .sum::<u64>()
            .to_string()
    };

    let excluded = full("Strong");
    assert_eq!(excluded["schema"], "model-workbench/contrast/v1");
    assert_eq!(excluded["request"]["mode"], "fairness");
    assert_eq!(excluded["input_changes"]["transition_system"], "identical");
    assert_eq!(excluded["baseline"]["result"]["verdict"], "violation");
    assert_eq!(excluded["baseline"]["replay"]["status"], "verified");
    assert_eq!(excluded["assessment"]["status"], "complete");
    assert_eq!(
        excluded["assessment"]["disposition"],
        "excluded_by_fairness"
    );
    assert_eq!(excluded["assessment"]["loop"]["closed"], true);
    assert_eq!(
        excluded["baseline"]["trigger_coverage"]["status"],
        "observed"
    );
    assert_eq!(excluded["assessment"]["fairness"]["rejected_count"], 1);
    assert_eq!(excluded["alternative"]["result"]["verdict"], "holds");

    let limit = through("Strong", ContrastStage::Assessment);
    let cutoff = invoke(
        source,
        property,
        "Weak",
        "Strong",
        &["--json", "--work-limit", &limit],
        3,
    );
    let cutoff: serde_json::Value = serde_json::from_str(&cutoff).unwrap();
    assert_eq!(cutoff["work"], limit);
    assert_eq!(cutoff["status"], "cutoff");
    assert_eq!(cutoff["assessment"], excluded["assessment"]);
    assert!(cutoff["alternative"]["result"]["verdict"].is_null());
    assert!(cutoff["alternative"]["result"].is_null());

    let survives = full("Weak");
    assert_eq!(survives["status"], "complete");
    assert_eq!(survives["assessment"]["disposition"], "survives");
    assert_eq!(
        survives["assessment"]["fairness"]["sampled_rejected_count"],
        0
    );
    assert_eq!(survives["alternative"]["result"]["verdict"], "violation");
    let limit = through("Weak", ContrastStage::AlternativeCheck);
    let cutoff = invoke(
        source,
        property,
        "Weak",
        "Weak",
        &["--json", "--work-limit", &limit],
        3,
    );
    let cutoff: serde_json::Value = serde_json::from_str(&cutoff).unwrap();
    assert_eq!(cutoff["alternative"]["result"]["verdict"], "violation");
    assert_eq!(cutoff["alternative"]["replay"]["status"], "unstarted");
    assert_eq!(cutoff["status"], "cutoff");

    let full_work: u64 = survives["work"].as_str().unwrap().parse().unwrap();
    let limit = (full_work - 1).to_string();
    let output = invoke(
        source,
        property,
        "Weak",
        "Weak",
        &["--json", "--work-limit", &limit],
        3,
    );
    let partial: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(partial["alternative"]["result"]["verdict"], "violation");
    assert_eq!(partial["alternative"]["replay"]["status"], "cutoff");
    assert!(partial["alternative"]["replay"]["sha256"].is_null());
    assert_eq!(partial["work_is_lower_bound"], true);
    let last = partial["stages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["name"], "alternative_replay");
    assert_eq!(last["status"], "cutoff");
    assert!(last["work"].is_null());
}

#[test]
fn json_contrast_reports_preflight_errors_with_source_identity() {
    let out = invoke(
        fixture::FAIR_LOCK,
        "NoStarvation",
        "Missing",
        "Strong",
        &["--json", "--work-limit", "0"],
        2,
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["schema"], "model-workbench/contrast/v1");
    assert_eq!(value["status"], "error");
    assert_eq!(value["diagnostic"]["kind"], "input");
    assert_eq!(value["work"], "0");
    assert_eq!(
        value["source_sha256"],
        prepare(fixture::FAIR_LOCK).unwrap().source_sha256()
    );
    assert!(value["baseline"].is_null());
    assert!(value["alternative"].is_null());
    assert!(value["assessment"].is_null());
    assert_eq!(value["stages"], serde_json::json!([]));
}

#[test]
fn json_contrast_preserves_started_check_diagnostics() {
    let source = r"
model EmptyInitial {
  var done: Bool
  init { false }
  temporal Progress = always(not done implies eventually(done))
  scenario A {}
  scenario B {}
  check Progress in A
  check Progress in B
}
";
    let out = invoke(source, "Progress", "A", "B", &["--json"], 2);
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["status"], "error");
    assert_eq!(report["diagnostic"]["kind"], "no_initial_state");
    assert_eq!(report["baseline"]["search_status"], "error");
    assert_eq!(report["baseline"]["diagnostic"], report["diagnostic"]);
    assert!(report["baseline"]["result"].is_null());
    assert_eq!(report["alternative"]["search_status"], "unstarted");
    assert!(report["assessment"]["disposition"].is_null());
    assert_eq!(report["stages"][0]["status"], "error");
    assert!(
        report["stages"][0]["work"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            > 0
    );
}

#[test]
fn json_contrast_keeps_blocker_counts_after_the_position_sample_cap() {
    let source = r"
model SampledRules {
  sig Client
  var done: Bool
  init { not done }
  action finish(c: Client) when not done { done := true }
  temporal Progress = always(not done implies eventually(done))
  scenario Base { scope Client = exactly 33 }
  scenario Fair extends Base { assume all c in Client: weak_fair(finish(c)) }
  check Progress in Base
  check Progress in Fair
}
";
    let out = invoke(source, "Progress", "Base", "Fair", &["--json"], 0);
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    let fairness = &value["assessment"]["fairness"];
    assert_eq!(fairness["rejected_count"], 33);
    assert_eq!(fairness["sampled_rejected_count"], 32);
    let rejected = fairness["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 33);
    assert_eq!(rejected[32]["enabled_count"], 1);
    assert_eq!(rejected[32]["occurrence_count"], 0);
    assert_eq!(rejected[32]["omitted_positions"], 1);
    assert_eq!(rejected[32]["enabled_at"], serde_json::json!([]));
}
