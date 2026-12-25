use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use model_workbench::{check, encode_trace, prepare, replay};

const MODEL: &str = r"
model Delivery {
  const empty: Seq<Bool, 0>
  const policy: Bool
  var done: Bool
  init { not done }
  action primary(on: Bool) when on and not done { done := true }
  action backup() when not done { done := true }
  temporal Delivered = always((not done) implies eventually(done))
  temporal Quiet = always(false implies eventually(done))

  scenario Base { bind empty = [] bind policy = true }
  scenario Primary extends Base { assume weak_fair(primary(true)) }
  scenario Backup extends Base { assume weak_fair(backup()) }
  scenario Both extends Primary { assume weak_fair(backup()) }
  scenario Bad extends Base { assume weak_fair(primary(head(empty))) }
  scenario Different extends Base { bind policy = false }

  check Delivered in Base
  check Delivered in Primary
  check Delivered in Backup
  check Delivered in Both
  check Delivered in Bad
  check Delivered in Different
  check Quiet in Base
}
";

fn execute(model: &Path, property: &str, selectors: &[&str], extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("fairness")
        .arg(model)
        .args(["--property", property])
        .args(selectors)
        .args(extra)
        .output()
        .unwrap()
}

fn run(model: &Path, property: &str, selectors: &[&str], extra: &[&str], exit: i32) -> String {
    let result = execute(model, property, selectors, extra);
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert_eq!(
        result.status.code(),
        Some(exit),
        "{selectors:?}\n{stdout}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    stdout
}

fn row<'a>(out: &'a str, scenario: &str) -> &'a str {
    let prefix = format!("scenario={scenario} ");
    out.lines().find(|line| line.starts_with(&prefix)).unwrap()
}

#[test]
fn complete_permutations_keep_incomparable_minima_and_original_traces() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    let document = prepare(MODEL).unwrap();
    let expected = check(&document, "Base", "Delivered", None).unwrap();
    for (i, (first, second)) in [("Primary", "Backup"), ("Backup", "Primary")]
        .into_iter()
        .enumerate()
    {
        let one = if first == "Primary" {
            "Primary=1,0"
        } else {
            "Backup=0,1"
        };
        let two = if second == "Backup" {
            "Backup=0,1"
        } else {
            "Primary=1,0"
        };
        let traces = temp.path().join(i.to_string());
        let order = [
            "--setting",
            one,
            "--setting",
            "Both=1,1",
            "--setting",
            two,
            "--setting",
            "Base=0,0",
        ];
        let out = run(
            &model,
            "Delivered",
            &order,
            &["--trace-dir", traces.to_str().unwrap()],
            0,
        );
        assert_eq!(
            out.lines().next(),
            Some("order=caller_coordinates universe=listed")
        );
        let scenarios: Vec<_> = out
            .lines()
            .filter_map(|line| line.strip_prefix("scenario="))
            .map(|rest| rest.split_once(' ').unwrap().0)
            .collect();
        assert_eq!(scenarios, [first, "Both", second, "Base"]);
        assert!(
            row(&out, "Primary")
                .contains("triggers=seen coordinates=1,0 minimality=minimal_among_listed")
        );
        assert!(
            row(&out, "Backup")
                .contains("triggers=seen coordinates=0,1 minimality=minimal_among_listed")
        );
        assert!(row(&out, "Both").contains(&format!("minimality=dominated predecessor={first}")));
        assert!(
            row(&out, "Base").contains("coordinates=0,0 minimality=violates evidence=replayed")
        );
        assert!(out.contains(&format!(
            "sufficient={first} comparison=complete evidence=complete"
        )));
        let saved = fs::read(traces.join("04-Base.trace.json")).unwrap();
        assert_eq!(saved, encode_trace(&expected).unwrap());
        assert_eq!(
            replay(&document, &saved, None).unwrap().selection.scenario,
            "Base"
        );
    }
}

#[test]
fn cutoff_and_incomplete_replay_are_reported_separately() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    let document = prepare(MODEL).unwrap();
    let primary = check(&document, "Primary", "Delivered", None).unwrap();
    let base = check(&document, "Base", "Delivered", None).unwrap();
    let cutoff = (primary.stats.work + 1).to_string();
    let out = run(
        &model,
        "Delivered",
        &[
            "--setting",
            "Primary=1,0",
            "--setting",
            "Base=0,0",
            "--setting",
            "Backup=0,1",
        ],
        &["--work-limit", &cutoff],
        3,
    );
    assert!(row(&out, "Primary").contains("minimality=unresolved_predecessor predecessor=Base"));
    assert!(row(&out, "Base").contains("verdict=cutoff"));
    assert_eq!(
        row(&out, "Backup"),
        "scenario=Backup verdict=unstarted triggers=unstarted coordinates=0,1 minimality=unresolved"
    );
    assert!(out.contains("sufficient=Primary comparison=partial evidence=complete"));

    let no_replay = (primary.stats.work + base.stats.work).to_string();
    let traces = temp.path().join("traces");
    let out = run(
        &model,
        "Delivered",
        &["--setting", "Primary=1,0", "--setting", "Base=0,0"],
        &[
            "--work-limit",
            &no_replay,
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        3,
    );
    assert!(row(&out, "Primary").contains("minimality=minimal_among_listed"));
    assert!(row(&out, "Base").contains("minimality=violates evidence=unstarted"));
    assert!(out.contains("sufficient=Primary comparison=complete evidence=partial"));
    assert_eq!(fs::read_dir(&traces).unwrap().count(), 0);

    let trace = encode_trace(&base).unwrap();
    let replay_work = replay(&document, &trace, None).unwrap().work;
    let one_short = (primary.stats.work + base.stats.work + replay_work - 1).to_string();
    let out = run(
        &model,
        "Delivered",
        &["--setting", "Primary=1,0", "--setting", "Base=0,0"],
        &[
            "--work-limit",
            &one_short,
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        3,
    );
    assert!(row(&out, "Primary").contains("minimality=minimal_among_listed"));
    assert!(row(&out, "Base").contains("minimality=violates evidence=cutoff"));
    assert!(out.contains("sufficient=Primary comparison=complete evidence=partial"));
    assert_eq!(fs::read_dir(&traces).unwrap().count(), 0);
}

#[test]
fn completed_lower_pass_dominates_despite_a_lower_diagnostic() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    let out = run(
        &model,
        "Delivered",
        &[
            "--setting",
            "Both=1,1",
            "--setting",
            "Primary=1,0",
            "--setting",
            "Bad=0,1",
            "--setting",
            "Base=0,0",
        ],
        &[],
        2,
    );
    assert!(row(&out, "Both").contains("minimality=dominated predecessor=Primary"));
    assert!(row(&out, "Primary").contains("minimality=unresolved_predecessor predecessor=Base"));
    assert!(row(&out, "Bad").contains("verdict=error"));
    assert!(row(&out, "Bad").contains("minimality=unresolved"));
    assert!(row(&out, "Bad").contains("EmptyHead"));
    assert!(row(&out, "Base").contains("verdict=unstarted"));
    assert!(out.contains("sufficient=Both comparison=partial evidence=complete"));
}

#[test]
fn sparse_caller_order_does_not_infer_a_missing_or_nonmonotone_result() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    let out = run(
        &model,
        "Delivered",
        &[
            "--setting",
            "Primary=3",
            "--setting",
            "Base=1",
            "--setting",
            "Both=0",
        ],
        &[],
        0,
    );
    assert!(row(&out, "Primary").contains("coordinates=3 minimality=dominated predecessor=Both"));
    assert!(row(&out, "Base").contains("coordinates=1 minimality=violates evidence=replayed"));
    assert!(row(&out, "Both").contains("coordinates=0 minimality=minimal_among_listed"));
    assert!(out.contains("sufficient=Primary comparison=complete evidence=complete"));
    assert_eq!(
        out.lines()
            .filter(|line| line.starts_with("scenario="))
            .count(),
        3
    );
}

#[test]
fn an_exact_pass_with_one_diagnostic_predecessor_remains_unresolved() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    let out = run(
        &model,
        "Delivered",
        &["--setting", "Primary=1", "--setting", "Bad=0"],
        &[],
        2,
    );
    assert!(row(&out, "Primary").contains("minimality=unresolved_predecessor predecessor=Bad"));
    assert!(row(&out, "Bad").contains("verdict=error"));
    assert!(row(&out, "Bad").contains("EmptyHead"));
    assert!(out.contains("sufficient=Primary comparison=partial evidence=complete"));
}

#[test]
fn malformed_or_noncomparable_settings_are_rejected_before_output() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    for &selectors in &[
        &["--scenario", "Base", "--setting", "Primary=1"][..],
        &["--setting", "Primary=1", "--scenario", "Base"],
        &["--setting", "Base="],
        &["--setting", "Base=1,,0"],
        &["--setting", "Base=256"],
        &["--setting", "Base=0", "--setting", "Base=1"],
        &["--setting", "Base=0", "--setting", "Primary=0"],
        &["--setting", "Base=0", "--setting", "Primary=1,0"],
        &["--setting", "Base=0", "--setting", "Different=1"],
    ] {
        assert!(run(&model, "Delivered", selectors, &[], 2).is_empty());
    }
}

#[test]
fn vacuous_holds_stay_explicit_and_ordinary_output_is_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    let out = run(&model, "Quiet", &["--setting", "Base=0"], &[], 0);
    assert!(
        row(&out, "Base").contains("triggers=absent coordinates=0 minimality=minimal_among_listed")
    );
    let check_work = check(&prepare(MODEL).unwrap(), "Base", "Quiet", None)
        .unwrap()
        .stats
        .work;
    let old = run(&model, "Quiet", &["--scenario", "Base"], &[], 0);
    assert_eq!(
        old,
        format!(
            "scenario=Base verdict=holds work={check_work} triggers=absent\nsufficient=Base comparison=complete evidence=complete check_work={check_work} verified_replay_work=0 work_limit={}\n",
            model_workbench::DEFAULT_WORK_LIMIT
        )
    );
    let insufficient = run(&model, "Delivered", &["--setting", "Base=0"], &[], 1);
    assert!(insufficient.contains("sufficient=- comparison=complete evidence=complete"));
}

#[path = "../../workbench/examples/fairness_fixture/print_shop.rs"]
mod print_shop;

#[test]
fn documented_print_shop_universe_has_one_minimum_and_twelve_replays() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("print-shop-settings.model");
    let traces = temp.path().join("print-shop-traces");
    let (source, settings) = print_shop::generate(false);
    fs::write(&model, source).unwrap();

    let settings_args: Vec<_> = settings
        .iter()
        .enumerate()
        .map(|(mask, (name, _))| {
            assert_eq!(*name, format!("SensitivityGround{mask}"));
            format!(
                "{name}={},{},{},{}",
                mask & 1,
                (mask >> 1) & 1,
                (mask >> 2) & 1,
                (mask >> 3) & 1
            )
        })
        .collect();
    let documented: Vec<_> = include_str!("../../../site/docs/models/print-shop.md")
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("--setting "))
        .map(|setting| setting.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(documented, settings_args);
    let selectors: Vec<_> = documented
        .iter()
        .flat_map(|selector| ["--setting", *selector])
        .collect();
    let out = run(
        &model,
        print_shop::PRINT_PROPERTY,
        &selectors,
        &["--trace-dir", traces.to_str().unwrap()],
        0,
    );
    assert!(out.contains("sufficient=SensitivityGround9 comparison=complete evidence=complete"));
    assert_eq!(
        out.lines()
            .filter(|line| line.starts_with("scenario="))
            .count(),
        16
    );

    let mut passing = Vec::new();
    let mut minima = Vec::new();
    for (mask, (name, _)) in settings.iter().enumerate() {
        let line = row(&out, name);
        let trace = traces.join(format!("{:02}-{name}.trace.json", mask + 1));
        if line.contains(" verdict=holds ") {
            passing.push(mask);
            assert!(!trace.exists());
            if line.contains(" minimality=minimal_among_listed") {
                minima.push(mask);
            } else {
                assert!(line.contains(" minimality=dominated predecessor=SensitivityGround9"));
            }
        } else {
            assert!(line.contains(" verdict=violation "));
            assert!(line.contains(" minimality=violates evidence=replayed"));
            let replayed = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("replay")
                .arg(&model)
                .arg(&trace)
                .output()
                .unwrap();
            assert!(
                replayed.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&replayed.stderr)
            );
            assert!(
                String::from_utf8(replayed.stdout)
                    .unwrap()
                    .contains(&format!("scenario={name} "))
            );
        }
    }
    assert_eq!(passing, [9, 11, 13, 15]);
    assert_eq!(minima, [9]);
    assert_eq!(fs::read_dir(traces).unwrap().count(), 12);
}

#[test]
fn graph_reuse_matches_cli_output_and_saved_evidence_in_both_modes() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    let traces = temp.path().join("evidence");
    fs::write(&model, MODEL).unwrap();
    let document = prepare(MODEL).unwrap();
    let checks = ["Primary", "Both", "Backup", "Base"]
        .map(|name| check(&document, name, "Delivered", None).unwrap());
    let ordinary_work: u64 = checks.iter().map(|report| report.stats.work).sum();
    let expected_trace = encode_trace(&checks[3]).unwrap();
    let replay_work = replay(&document, &expected_trace, None).unwrap().work;
    let trace_path = traces.join("04-Base.trace.json");
    let scenario_mode = [
        "--scenario",
        "Primary",
        "--scenario",
        "Both",
        "--scenario",
        "Backup",
        "--scenario",
        "Base",
    ];
    let setting_mode = [
        "--setting",
        "Primary=1,0",
        "--setting",
        "Both=1,1",
        "--setting",
        "Backup=0,1",
        "--setting",
        "Base=0,0",
    ];
    for selectors in [scenario_mode, setting_mode] {
        for (limit, exit) in [
            (checks[0].stats.work + 1, 3),
            (ordinary_work - 1, 3),
            (ordinary_work, 3),
            (ordinary_work + replay_work - 1, 3),
            (ordinary_work + replay_work, 0),
        ] {
            let limit = limit.to_string();
            let trace_dir = traces.to_str().unwrap();
            let args = ["--work-limit", &limit, "--trace-dir", trace_dir];
            let fresh = execute(&model, "Delivered", &selectors, &args);
            assert_eq!(fresh.status.code(), Some(exit));
            if exit == 0 {
                assert_eq!(fs::read(&trace_path).unwrap(), expected_trace);
                fs::remove_file(&trace_path).unwrap();
            }
            assert_eq!(fs::read_dir(&traces).unwrap().count(), 0);

            let reused = execute(
                &model,
                "Delivered",
                &selectors,
                &[&args[..], &["--reuse-graph"]].concat(),
            );
            assert_eq!(reused.status, fresh.status);
            assert_eq!(reused.stdout, fresh.stdout);
            assert_eq!(reused.stderr, fresh.stderr);
            if exit == 0 {
                assert_eq!(fs::read(&trace_path).unwrap(), expected_trace);
                fs::remove_file(&trace_path).unwrap();
            }
            assert_eq!(fs::read_dir(&traces).unwrap().count(), 0);
        }
    }
}

#[test]
fn fairness_json_reports_incomparable_minima_and_predecessor_identity() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    let selectors = [
        "--setting",
        "Primary=1,0",
        "--setting",
        "Both=1,1",
        "--setting",
        "Backup=0,1",
        "--setting",
        "Base=0,0",
    ];
    let result: serde_json::Value =
        serde_json::from_str(&run(&model, "Delivered", &selectors, &["--json"], 0)).unwrap();
    assert_eq!(result["request"]["mode"], "settings");
    assert_eq!(
        result["rows"][0]["setting"]["minimality"],
        "minimal_among_listed"
    );
    assert_eq!(
        result["rows"][1]["setting"]["coordinates"],
        serde_json::json!([1, 1])
    );
    assert_eq!(result["rows"][1]["setting"]["predecessor"]["ordinal"], 0);
    assert_eq!(
        result["rows"][1]["setting"]["predecessor"]["scenario"],
        "Primary"
    );
    assert_eq!(
        result["rows"][2]["setting"]["minimality"],
        "minimal_among_listed"
    );
    assert_eq!(result["rows"][3]["setting"]["minimality"], "violates");
    assert_eq!(result["rows"][3]["evidence"]["status"], "verified");
}

#[test]
fn fairness_json_does_not_certify_a_pass_with_an_unstarted_predecessor() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("delivery.model");
    fs::write(&model, MODEL).unwrap();
    let document = prepare(MODEL).unwrap();
    let limit = check(&document, "Primary", "Delivered", None)
        .unwrap()
        .stats
        .work
        .to_string();
    let result: serde_json::Value = serde_json::from_str(&run(
        &model,
        "Delivered",
        &["--setting", "Primary=1,0", "--setting", "Base=0,0"],
        &["--json", "--work-limit", &limit],
        3,
    ))
    .unwrap();
    assert_eq!(result["request"]["order"], "caller_coordinates");
    assert_eq!(result["request"]["universe"], "listed");
    assert_eq!(result["rows"][0]["result"]["verdict"], "holds");
    assert_eq!(
        result["rows"][0]["setting"]["minimality"],
        "unresolved_predecessor"
    );
    assert_eq!(result["rows"][0]["setting"]["predecessor"]["ordinal"], 1);
    assert_eq!(
        result["rows"][0]["setting"]["predecessor"]["scenario"],
        "Base"
    );
    assert_eq!(result["rows"][1]["status"], "unstarted");
    assert!(result["rows"][1]["result"].is_null());
}
