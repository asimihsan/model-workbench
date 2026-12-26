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
