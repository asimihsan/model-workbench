use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use model_workbench_protocol::check::v2::Envelope;
use serde_json::Value;

const SOURCE: &str = r"
model Checks {
    var active: Bool
    init { not active }
    action start() when not active { active := true }
    invariant Stable = not active
    predicate Running = active
    const enabled: Bool
    predicate Enabled = enabled
    scenario A { bind enabled = true }
    scenario B { bind enabled = false }
    scenario C { bind enabled = true }
    find reachable Running in B expect found
    check Stable in A expect violation
    find reachable Running in A expect found
    find instance Enabled in C expect found
}
";

fn check(model: &Path, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(model)
        .args(options)
        .output()
        .unwrap()
}

#[test]
fn filtered_batch_preserves_source_order_cutoffs_and_authored_expectations() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("checks.model");
    fs::write(&model, SOURCE).unwrap();
    let chosen = [
        "--scenario",
        "A",
        "--property",
        "Stable",
        "--all",
        "--scenario",
        "B",
        "--property",
        "Running",
        "--solver",
        "exhaustive",
    ];
    for (extra, code) in [
        (["--json"].as_slice(), 0),
        (&["--json", "--work-limit", "0"], 3),
    ] {
        let options = [chosen.as_slice(), extra].concat();
        let output = check(&model, &options);
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let validated = Envelope::decode(&output.stdout).unwrap();
        let original: Value = serde_json::from_slice(&output.stdout).unwrap();
        let schema: Value =
            serde_json::from_str(include_str!("../../../schemas/check-all-v2.json")).unwrap();
        let validator = jsonschema::draft202012::new(&schema).unwrap();
        validator.validate(&original).unwrap();
        let mut mislabeled = original.clone();
        mislabeled["schema"] = Value::from("model-workbench/check-all/v2");
        assert!(!validator.is_valid(&mislabeled));
        let mut missing_selection = original.clone();
        missing_selection["request"]
            .as_object_mut()
            .unwrap()
            .remove("selection");
        assert!(!validator.is_valid(&missing_selection));
        assert_eq!(original["schema"], "model-workbench/check-selection/v1");
        assert_eq!(original["totals"]["queries"], "3");
        assert_eq!(
            original["request"]["selection"]["missing_combinations"],
            "1"
        );
        assert_eq!(
            validated.header.request.selection.unwrap().declared.len(),
            4
        );
        let ids = validated
            .rows
            .iter()
            .map(|row| (row.query.scenario.as_ref(), row.query.property.as_ref()))
            .collect::<Vec<_>>();
        assert_eq!(ids, [("B", "Running"), ("A", "Stable"), ("A", "Running")]);
        for (row, verdict) in
            original["rows"]
                .as_array()
                .unwrap()
                .iter()
                .zip(["found", "violation", "found"])
        {
            if code == 0 {
                assert_eq!(row["result"]["verdict"], verdict);
                assert_eq!(row["result"]["judgement"], "met");
            } else if let Some(result) = row.get("result") {
                assert_eq!(result["verdict"], "cutoff");
            } else {
                assert_eq!(row["diagnostic"]["kind"], "cutoff");
            }
        }

        let mut replaced = original.clone();
        replaced["rows"][1] = replaced["rows"][0].clone();
        assert!(Envelope::decode(&serde_json::to_vec(&replaced).unwrap()).is_err());
        let mut reordered = original.clone();
        reordered["rows"].as_array_mut().unwrap().swap(0, 2);
        assert!(Envelope::decode(&serde_json::to_vec(&reordered).unwrap()).is_err());
        let mut malformed = original.clone();
        malformed["request"]["selection"]["filters"] =
            serde_json::json!([["A", "B"], ["Stable", "Running"]]);
        assert!(Envelope::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
        let mut incomplete = original.clone();
        incomplete["rows"].as_array_mut().unwrap().pop();
        assert!(Envelope::decode(&serde_json::to_vec(&incomplete).unwrap()).is_err());
    }

    for solver in [None, Some("exhaustive")] {
        let mut options = chosen[..chosen.len() - 2].to_vec();
        if let Some(solver) = solver {
            options.extend(["--solver", solver]);
        }
        let output = check(&model, &options);
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("selected=3 declared=4 missing_combinations=1"));
        assert!(text.contains("undeclared combination: Stable in B"));
    }
}

#[test]
fn invalid_batch_filters_do_not_run_checks_or_create_trace_paths() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("checks.model");
    fs::write(&model, SOURCE).unwrap();
    let trace = temp.path().join("traces");
    for invalid in [
        &["--scenario", "Missing"][..],
        &["--scenario", "A", "--scenario", "A"],
        &["--scenario", "A", "--scenario", "C", "--property", "Stable"],
        &["--scenario", "A", "--json-v1"],
        &["--scenario", "A", "--json-v2"],
    ] {
        let options = [
            &["--all", "--trace-dir", trace.to_str().unwrap()][..],
            invalid,
        ]
        .concat();
        let output = check(&model, &options);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(!trace.exists());
    }
}

#[test]
fn comparison_marks_omitted_queries_as_unchecked() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("checks.model");
    fs::write(&model, SOURCE).unwrap();
    let full = check(&model, &["--all", "--json", "--solver", "exhaustive"]);
    let selected = check(
        &model,
        &[
            "--all",
            "--json",
            "--scenario",
            "C",
            "--solver",
            "exhaustive",
        ],
    );
    assert!(full.status.success(), "{full:?}");
    assert!(selected.status.success(), "{selected:?}");
    let before = temp.path().join("before.json");
    let after = temp.path().join("after.json");
    fs::write(&before, full.stdout).unwrap();
    fs::write(&after, &selected.stdout).unwrap();
    let compared = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("compare-runs")
        .arg(&before)
        .arg(&after)
        .output()
        .unwrap();
    assert!(compared.status.success(), "{compared:?}");
    let text = String::from_utf8(compared.stdout).unwrap();
    assert!(text.contains("before_inventory=known after_inventory=selected"));
    assert!(text.contains("comparison=not_checked_after"));
    assert!(text.contains("comparison=matching_completed"));

    let mut mislabeled: Value = serde_json::from_slice(&selected.stdout).unwrap();
    mislabeled["schema"] = Value::from("model-workbench/check-all/v2");
    fs::write(&after, serde_json::to_vec(&mislabeled).unwrap()).unwrap();
    let compared = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("compare-runs")
        .arg(&before)
        .arg(&after)
        .output()
        .unwrap();
    assert_eq!(compared.status.code(), Some(2), "{compared:?}");
    assert!(
        String::from_utf8_lossy(&compared.stderr)
            .contains("full batch cannot contain a query selection")
    );
}

#[test]
fn batch_saves_and_replays_traces_with_long_labels() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("long-labels.model");
    let scenario = format!("Design{}", "S".repeat(111));
    let prefix = "Property".to_owned() + &"P".repeat(117);
    let boundary = format!("{prefix}A");
    let over_limit = format!("{prefix}BC");
    let other = format!("{prefix}BD");
    assert_eq!(format!("{scenario}-{boundary}.trace.json").len(), 255);
    fs::write(
        &model,
        format!(
            "model LongLabels {{
                var safe: Bool
                init {{ not safe }}
                invariant {boundary} = safe
                invariant {over_limit} = safe
                invariant {other} = safe
                scenario {scenario} {{}}
                check {boundary} in {scenario} expect violation
                check {over_limit} in {scenario} expect violation
                check {other} in {scenario} expect violation
            }}"
        ),
    )
    .unwrap();

    for (name, flags) in [
        ("ordinary", &["--json"][..]),
        ("legacy", &["--json-v1"][..]),
        #[cfg(feature = "behavioral-reduction-study")]
        ("reduced", &["--json", "--reduce-safety"][..]),
    ] {
        let directory = temp.path().join(name);
        let fixed = ["--all", "--trace-dir", directory.to_str().unwrap()];
        let output = check(&model, &[fixed.as_slice(), flags].concat());
        assert!(
            output.status.success(),
            "{name} batch failed: {} {}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            directory
                .join(format!("{scenario}-{boundary}.trace.json"))
                .is_file()
        );
        let mut evidence = fs::read_dir(&directory)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                assert!(path.file_name().unwrap().len() <= 255);
                let trace: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                assert_eq!(trace["payload"]["scenario"], scenario);
                let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                    .arg("replay")
                    .arg(&model)
                    .arg(&path)
                    .output()
                    .unwrap();
                assert!(replay.status.success(), "{replay:?}");
                (
                    trace["payload"]["property"].as_str().unwrap().to_owned(),
                    path,
                )
            })
            .collect::<Vec<_>>();
        evidence.sort();
        assert_eq!(
            evidence
                .iter()
                .map(|(property, _)| property.as_str())
                .collect::<Vec<_>>(),
            [boundary.as_str(), over_limit.as_str(), other.as_str()]
        );
        assert!(evidence[1].1.ends_with(
            "batch.afd5bcb5d1d38bc7a95fb2e48807d846075b585ba317caebce78c7b41582d334.trace.json"
        ));
        assert!(evidence[2].1.ends_with(
            "batch.8ec7546e4f07257a4aba799ab4dc35f3f82b35c68b25b4ebbdf734e9d9bc4ecf.trace.json"
        ));
        if flags.contains(&"--json") {
            let filtered = check(
                &model,
                &[fixed.as_slice(), flags, &["--property", &other]].concat(),
            );
            assert!(filtered.status.success(), "{filtered:?}");
        }
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 3);
    }
}
