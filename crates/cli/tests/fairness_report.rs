use std::{fs, path::Path, process::Command};

use model_workbench::{check, prepare};

const LOCK: &str = "examples/fair-lock/fair_lock.model";
const LOCK_SOURCE: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

fn run(args: &[&str], exit: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{args:?}\n{stdout}\n{stderr}"
    );
    stdout
}

#[test]
fn fairness_replays_before_export_and_preserves_the_scenario() {
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path().to_str().unwrap();
    let args = [
        "fairness",
        LOCK,
        "--property",
        "NoStarvation",
        "--scenario",
        "Weak",
        "--scenario",
        "Strong",
        "--trace-dir",
        directory,
    ];
    let out = run(&args, 0);
    assert!(out.contains("scenario=Weak verdict=violation"));
    assert!(out.contains("evidence=replayed"));
    assert!(out.contains("sufficient=Strong comparison=complete evidence=complete"));
    let trace = folder.path().join("01-Weak.trace.json");
    let expected_bytes = fs::read(&trace).unwrap();
    let document = prepare(LOCK_SOURCE).unwrap();
    let exact = check(&document, "Weak", "NoStarvation", None).unwrap();
    assert_eq!(
        expected_bytes,
        model_workbench::encode_trace(&exact).unwrap()
    );
    run(&["replay", LOCK, trace.to_str().unwrap()], 0);
    assert!(run(&args, 2).contains("trace_error="));
    assert_eq!(fs::read(trace).unwrap(), expected_bytes);
}

#[test]
fn comparison_and_replay_share_one_remaining_budget() {
    let folder = tempfile::tempdir().unwrap();
    let document = prepare(LOCK_SOURCE).unwrap();
    let weak = check(&document, "Weak", "NoStarvation", None).unwrap();
    let strong = check(&document, "Strong", "NoStarvation", None).unwrap();
    for (limit, expected) in [
        (0, "scenario=Weak verdict=unstarted"),
        (weak.stats.work, "scenario=Strong verdict=unstarted"),
        (
            weak.stats.work + strong.stats.work - 1,
            "scenario=Strong verdict=cutoff",
        ),
    ] {
        let out = run(
            &[
                "fairness",
                LOCK,
                "--property",
                "NoStarvation",
                "--scenario",
                "Weak",
                "--scenario",
                "Strong",
                "--work-limit",
                &limit.to_string(),
            ],
            3,
        );
        assert!(out.contains(expected), "{out}");
        assert!(out.contains("sufficient=- comparison=partial"), "{out}");
    }

    let limit = weak.stats.work + strong.stats.work;
    let out = run(
        &[
            "fairness",
            LOCK,
            "--property",
            "NoStarvation",
            "--scenario",
            "Weak",
            "--scenario",
            "Strong",
            "--work-limit",
            &limit.to_string(),
            "--trace-dir",
            folder.path().to_str().unwrap(),
        ],
        3,
    );
    assert!(out.contains("evidence=unstarted"));
    assert!(out.contains("sufficient=Strong comparison=complete evidence=partial"));
    assert!(folder.path().read_dir().unwrap().next().is_none());

    let trace = model_workbench::encode_trace(&weak).unwrap();
    let replay_work = model_workbench::replay(&document, &trace, None)
        .unwrap()
        .work;
    let out = run(
        &[
            "fairness",
            LOCK,
            "--property",
            "NoStarvation",
            "--scenario",
            "Weak",
            "--scenario",
            "Strong",
            "--work-limit",
            &(limit + replay_work - 1).to_string(),
        ],
        3,
    );
    assert!(out.contains("evidence=cutoff"));
    assert!(out.contains("sufficient=Strong comparison=complete evidence=partial"));
    let out = run(
        &[
            "fairness",
            LOCK,
            "--property",
            "NoStarvation",
            "--scenario",
            "Weak",
            "--scenario",
            "Strong",
            "--work-limit",
            &(limit + replay_work).to_string(),
        ],
        0,
    );
    assert!(out.contains(&format!("verified_replay_work={replay_work}")));
}

#[test]
fn a_complete_list_can_have_no_sufficient_scenario() {
    let out = run(
        &[
            "fairness",
            LOCK,
            "--property",
            "NoStarvation",
            "--scenario",
            "Weak",
        ],
        1,
    );
    assert!(out.contains("sufficient=- comparison=complete evidence=complete"));
}

#[test]
fn fairness_accepts_a_source_bound_instance_for_unfixed_constants() {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("pinned.model");
    let pin = folder.path().join("pinned.instance.json");
    let source = r"
model Delivery {
  const enabled: Bool
  var done: Bool
  init { not done }
  action deliver() when enabled and not done { done := true }
  temporal Delivered = always((not done) implies eventually(done))
  scenario Fixed { bind enabled = true }
  scenario Free { assume weak_fair(deliver()) }
  check Delivered in Fixed
  check Delivered in Free
}
";
    fs::write(&model, source).unwrap();
    let document = prepare(source).unwrap();
    let fixed = check(&document, "Fixed", "Delivered", None).unwrap();
    fs::write(&pin, model_workbench::encode_instance(&fixed).unwrap()).unwrap();

    let mut args = vec![
        "fairness",
        model.to_str().unwrap(),
        "--property",
        "Delivered",
        "--scenario",
        "Fixed",
        "--scenario",
        "Free",
    ];
    assert!(run(&args, 2).is_empty());
    args.extend(["--instance", pin.to_str().unwrap()]);
    let out = run(&args, 0);
    assert!(out.contains("scenario=Fixed verdict=violation"));
    assert!(out.contains("scenario=Free verdict=holds"));
    assert!(out.contains("sufficient=Free comparison=complete evidence=complete"));
}

#[test]
fn a_completed_replay_leaves_only_the_remaining_evidence_budget() {
    let folder = tempfile::tempdir().unwrap();
    let document = prepare(LOCK_SOURCE).unwrap();
    let weak = check(&document, "Weak", "NoStarvation", None).unwrap();
    let trace = model_workbench::encode_trace(&weak).unwrap();
    let replay_work = model_workbench::replay(&document, &trace, None)
        .unwrap()
        .work;
    let limit = 2 * weak.stats.work + replay_work;
    let out = run(
        &[
            "fairness",
            LOCK,
            "--property",
            "NoStarvation",
            "--scenario",
            "Weak",
            "--scenario",
            "Weak",
            "--work-limit",
            &limit.to_string(),
            "--trace-dir",
            folder.path().to_str().unwrap(),
        ],
        3,
    );
    assert_eq!(out.matches("evidence=replayed").count(), 1);
    assert_eq!(out.matches("evidence=unstarted").count(), 1);
    assert!(out.contains("sufficient=- comparison=complete evidence=partial"));
    assert_eq!(
        fs::read(folder.path().join("01-Weak.trace.json")).unwrap(),
        trace
    );
    assert!(!folder.path().join("02-Weak.trace.json").exists());
}

#[test]
fn ordered_batches_preserve_sufficiency_and_share_the_exact_replay_budget() {
    let document = prepare(LOCK_SOURCE).unwrap();
    let weak = check(&document, "Weak", "NoStarvation", None).unwrap();
    let strong = check(&document, "Strong", "NoStarvation", None).unwrap();
    let trace = model_workbench::encode_trace(&weak).unwrap();
    let replay_work = model_workbench::replay(&document, &trace, None)
        .unwrap()
        .work;
    assert!(replay_work > 1);

    for mask in 0u32..8 {
        let weak_count = u64::from(mask.count_ones());
        let check_work = weak_count * weak.stats.work + (3 - weak_count) * strong.stats.work;
        let names = [1, 2, 4].map(|bit| if mask & bit == 0 { "Strong" } else { "Weak" });
        let sufficient = if weak_count == 3 { "-" } else { "Strong" };
        for verified in 0..=weak_count {
            for short in [false, true] {
                let partial = verified < weak_count;
                if short && !partial {
                    continue;
                }
                let incomplete_work = if short { replay_work - 1 } else { 0 };
                let limit = check_work + verified * replay_work + incomplete_work;
                let limit_text = limit.to_string();
                let mut args = vec!["fairness", LOCK, "--property", "NoStarvation"];
                for name in names {
                    args.extend(["--scenario", name]);
                }
                args.extend(["--work-limit", &limit_text]);
                let status = if partial {
                    3
                } else {
                    i32::from(weak_count == 3)
                };
                let output = run(&args, status);
                let rows = output.lines().collect::<Vec<_>>();
                assert_eq!(rows.len(), 4, "{output}");
                let mut remaining = verified;
                let mut first_unverified = true;
                for (row, name) in rows.iter().zip(names) {
                    if name == "Strong" {
                        assert!(
                            row.starts_with("scenario=Strong verdict=holds "),
                            "{output}"
                        );
                        continue;
                    }
                    assert!(
                        row.starts_with("scenario=Weak verdict=violation "),
                        "{output}"
                    );
                    let evidence = if remaining > 0 {
                        remaining -= 1;
                        "replayed"
                    } else {
                        let evidence = if short && first_unverified {
                            "cutoff"
                        } else {
                            "unstarted"
                        };
                        first_unverified = false;
                        evidence
                    };
                    assert!(row.contains(&format!(" evidence={evidence}")), "{output}");
                }
                let evidence = if partial { "partial" } else { "complete" };
                assert_eq!(
                    rows[3],
                    format!(
                        "sufficient={sufficient} comparison=complete evidence={evidence} check_work={check_work} verified_replay_work={} work_limit={limit}",
                        verified * replay_work,
                    )
                );
            }
        }
    }
}

#[test]
fn alternative_fairness_settings_and_vacuous_holds_stay_distinct() {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("alternatives.model");
    fs::write(
        &model,
        r"
model Delivery {
  var done: Bool
  init { not done }

  action primary() when not done { done := true }
  action backup() when not done { done := true }
  temporal Delivered = always((not done) implies eventually(done))
  temporal Untriggered = always((done and not done) implies eventually(done))

  scenario Base {}
  scenario Primary extends Base { assume weak_fair(primary()) }
  scenario Backup extends Base { assume weak_fair(backup()) }
  scenario none extends Primary {}
  check Delivered in Base
  check Delivered in Primary
  check Delivered in Backup
  check Delivered in none
  check Untriggered in Base
}
",
    )
    .unwrap();
    let model = model.to_str().unwrap();
    for (first, second) in [("Primary", "Backup"), ("Backup", "Primary")] {
        let out = run(
            &[
                "fairness",
                model,
                "--property",
                "Delivered",
                "--scenario",
                "Base",
                "--scenario",
                first,
                "--scenario",
                second,
            ],
            0,
        );
        assert!(out.contains("scenario=Base verdict=violation"));
        assert!(out.contains(&format!("scenario={first} verdict=holds")));
        assert!(out.contains(&format!("scenario={second} verdict=holds")));
        assert!(out.contains(&format!("sufficient={first} comparison=complete")));
    }
    let out = run(
        &[
            "fairness",
            model,
            "--property",
            "Untriggered",
            "--scenario",
            "Base",
        ],
        0,
    );
    assert!(out.contains("triggers=absent"));
    assert!(out.contains("sufficient=Base comparison=complete"));
    let out = run(
        &[
            "fairness",
            model,
            "--property",
            "Delivered",
            "--scenario",
            "none",
        ],
        0,
    );
    assert!(out.contains("sufficient=none comparison=complete"));
}
