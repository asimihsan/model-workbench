#[path = "event_sensitivity/progress.rs"]
mod progress;

use std::process::{Command, Output};

use serde_json::{Value, json};

fn command(events: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    command.args([
        "sensitivity",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/weather_events.model"
        ),
        "--scenario",
        "Everything",
        "--property",
        "PicnicGoesOn",
        "--events",
        events,
    ]);
    command
}

fn run(events: &str, flags: &[&str]) -> Output {
    command(events).args(flags).output().unwrap()
}

const EVENTS: &str = "wind,rain,ants,lateGuests";

#[test]
fn all_weather_settings_match_the_independent_truth_table_and_replay() {
    let funded = |jobs| {
        run(
            EVENTS,
            &[
                "--json",
                "--jobs",
                jobs,
                "--work-limit",
                "1000000",
                "--cell-work-limit",
                "10000",
            ],
        )
    };
    let serial = funded("1");
    assert_eq!(serial.status.code(), Some(1), "{serial:?}");
    for jobs in ["2", "4", "8"] {
        let parallel = funded(jobs);
        assert_eq!(parallel.status, serial.status);
        assert_eq!(parallel.stdout, serial.stdout);
    }
    let root = tempfile::tempdir().unwrap();
    let evidence_dir = root.path().join("nested").join("evidence");
    let output = run(
        EVENTS,
        &["--json", "--trace-dir", evidence_dir.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/event-sensitivity/v2");
    assert_eq!(report["event_comparisons"], json!([]));
    let summary = &report["events"];
    let schema = serde_json::to_value(model_workbench_protocol::event_subsets::schema()).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    validator.validate(summary).unwrap();
    let mut malformed = summary.clone();
    malformed["groups"][0]["complete"] = json!("yes");
    assert!(!validator.is_valid(&malformed));
    let group = &summary["groups"][0];
    assert_eq!(group["complete"], true);
    let minima = group["minimal_failing"].as_array().unwrap();
    assert_eq!(minima.len(), 1);
    assert_eq!(minima[0]["enabled"], json!(["rain", "wind"]));
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 16);
    let mut settings = std::collections::BTreeSet::new();
    for row in rows {
        let bindings = row["identity"]["event_bindings"].as_array().unwrap();
        let enabled = bindings
            .iter()
            .filter(|b| b["value"] == json!({"kind":"bool","value":true}))
            .map(|b| b["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        let expected = if enabled.contains(&"rain") && enabled.contains(&"wind") {
            "violation"
        } else {
            "holds"
        };
        assert_eq!(row["cells"][0]["status"], expected, "{bindings:?}");
        assert!(settings.insert(enabled));
    }
    let location = &minima[0]["evidence"];
    let evidence = &rows[location["row"].as_u64().unwrap() as usize]["cells"][0]["evidence"];
    assert_eq!(location["cell"], 0);
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(evidence_dir.join(evidence["model_file"].as_str().unwrap()))
        .arg(evidence_dir.join(evidence["trace_file"].as_str().unwrap()))
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");
}

#[test]
fn polarity_cutoffs_and_conflicts_are_visible() {
    let output = run("rain=false,wind", &[]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("rain=false") && text.contains("Minimal failing set: wind"),
        "{text}"
    );
    let output = run(EVENTS, &["--work-limit", "0", "--json"]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let group = &report["events"]["groups"][0];
    assert_eq!(group["complete"], false);
    assert_eq!(group["minimal_failing"], json!([]));
    for flags in [
        &["--pairs"][..],
        &["--subsets"],
        &["--rules", "wind"],
        &["--sweep", "wind", "--value", "true"],
    ] {
        assert_eq!(run(EVENTS, flags).status.code(), Some(2));
    }
    for events in ["rain=maybe", "rain,rain=false", "wind,", ""] {
        assert_eq!(run(events, &[]).status.code(), Some(2));
    }
}

#[test]
fn compares_identical_hail_settings_even_when_minimal_failures_change() {
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/outcome-inventory/garden.model"
    );
    let command = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .args([
                "sensitivity",
                source,
                "--scenario",
                "Shed",
                "--scenario",
                "NoShed",
                "--property",
                "BedIsWatered",
                "--events",
                "hailPossible",
            ])
            .args(flags)
            .output()
            .unwrap()
    };
    let full = command(&["--json"]);
    assert_eq!(full.status.code(), Some(1), "{full:?}");
    let mut report: Value = serde_json::from_slice(&full.stdout).unwrap();
    let comparisons = &report["event_comparisons"];
    let schema =
        serde_json::to_value(model_workbench_protocol::event_subsets::comparisons_schema())
            .unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    validator.validate(comparisons).unwrap();
    let mut malformed = comparisons.clone();
    malformed[0]["assignments"][0]["outcome"] = json!("holds");
    assert!(!validator.is_valid(&malformed));
    assert_eq!(comparisons.as_array().unwrap().len(), 1);
    let comparison = &comparisons[0];
    assert_eq!(comparison["first"], "NoShed");
    assert_eq!(comparison["second"], "Shed");
    assert_eq!(comparison["property"], "BedIsWatered");
    assert_eq!(
        report["events"]["groups"][0]["minimal_failing"][0]["enabled"],
        json!([])
    );
    assert_eq!(
        report["events"]["groups"][1]["minimal_failing"][0]["enabled"],
        json!(["hailPossible"])
    );
    assert_eq!(comparison["assignments"].as_array().unwrap().len(), 2);
    let rows = report["rows"].as_array().unwrap();
    for pair in comparison["assignments"].as_array().unwrap() {
        let first = &rows[pair["first_row"].as_u64().unwrap() as usize];
        let second = &rows[pair["second_row"].as_u64().unwrap() as usize];
        let binding = &first["identity"]["event_bindings"];
        assert_eq!(binding, &second["identity"]["event_bindings"]);
        let hail = binding[0]["value"]["value"].as_bool().unwrap();
        let expected = if hail {
            "both_violate"
        } else {
            "first_only_violates"
        };
        assert_eq!(pair["outcome"], expected);
    }
    let end: u64 = report["charged_work"].as_str().unwrap().parse().unwrap();
    let below = command(&["--json", "--work-limit", &(end - 1).to_string()]);
    let below: Value = serde_json::from_slice(&below.stdout).unwrap();
    assert_eq!(
        below["event_comparisons"][0]["assignments"][1]["outcome"],
        "unresolved"
    );
    assert_eq!(below["rows"][3]["cells"][0]["status"], "violation");
    assert_eq!(
        below["rows"][3]["cells"][0]["evidence"]["status"],
        "incomplete"
    );
    assert_eq!(
        below["event_comparisons"][0]["assignments"][0],
        comparisons[0]["assignments"][0]
    );
    let legacy = command(&["--json-v1"]);
    assert_eq!(legacy.status, full.status);
    let legacy: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    report["schema"] = json!("model-workbench/event-sensitivity/v1");
    report.as_object_mut().unwrap().remove("event_comparisons");
    assert_eq!(legacy, report);
}

#[test]
fn enum_event_sweep_keeps_exclusive_values_and_unmodified_baselines() {
    let source = include_str!("../../../examples/outcome-inventory/garden_cover.model");
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("garden.model");
    std::fs::write(&path, source).unwrap();
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("sensitivity")
            .arg(&path)
            .args([
                "--scenario",
                "Shed",
                "--scenario",
                "NoShed",
                "--property",
                "BedIsWatered",
                "--events",
                "hailPossible",
                "--sweep",
                "cover",
                "--value",
                "Canopy",
                "--value",
                "Open",
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    let output = run(&["--json", "--trace-dir", directory.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let parameter = &report["event_parameter"];
    let schema =
        serde_json::to_value(model_workbench_protocol::event_subsets::parameter_schema()).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    validator.validate(parameter).unwrap();
    assert_eq!(parameter["baseline_rows"], json!([5, 0]));
    assert_eq!(parameter["settings"].as_array().unwrap().len(), 2);
    assert_eq!(report["event_comparisons"].as_array().unwrap().len(), 2);
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    for (index, row) in rows.iter().enumerate() {
        let identity = &row["identity"];
        let cover = identity["parameter"]["value"]["value"]["name"]
            .as_str()
            .unwrap();
        assert_eq!(identity["parameter"]["value"]["value"]["sort"], "Cover");
        if index == 0 {
            assert_eq!(cover, "Indoor");
            assert_eq!(identity["scenario"], "Shed");
            assert_eq!(identity["derived_scenario"], "Shed");
        } else {
            assert_eq!(identity["version"], 5);
            assert_eq!(cover, if index < 5 { "Canopy" } else { "Open" });
            assert_eq!(identity["event_bindings"].as_array().unwrap().len(), 1);
        }
        let binds = row["effective"]["bindings"].as_array().unwrap();
        let hail = binds.iter().find(|b| b["name"] == "hailPossible").unwrap()["value"]["value"]
            .as_bool()
            .unwrap();
        let expected = if identity["scenario"] == "NoShed" || (cover == "Open" && hail) {
            "violation"
        } else {
            "holds"
        };
        assert_eq!(row["cells"][0]["status"], expected, "{row}");
        let matching_cover: Vec<_> = binds.iter().filter(|b| b["name"] == "cover").collect();
        assert_eq!(matching_cover.len(), 1);
        assert_eq!(matching_cover[0]["value"], identity["parameter"]["value"]);
    }
    for (index, comparison) in report["event_comparisons"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let cover = comparison["parameter"]["value"]["value"]["name"]
            .as_str()
            .unwrap();
        assert_eq!(cover, if index == 0 { "Canopy" } else { "Open" });
        for (mask, case) in comparison["assignments"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            assert_eq!(
                case["outcome"],
                if index == 1 && mask == 1 {
                    "both_violate"
                } else {
                    "first_only_violates"
                }
            );
            let first = &rows[case["first_row"].as_u64().unwrap() as usize]["identity"];
            let second = &rows[case["second_row"].as_u64().unwrap() as usize]["identity"];
            assert_eq!(first["parameter"], second["parameter"]);
            assert_eq!(first["event_bindings"], second["event_bindings"]);
        }
    }
    let published = &rows[8]["cells"][0]["evidence"];
    let trace = std::fs::read(
        directory
            .path()
            .join(published["trace_file"].as_str().unwrap()),
    )
    .unwrap();
    let document = model_workbench::prepare(source).unwrap();
    let mut identity: model_workbench::RuleSettingIdentity =
        serde_json::from_value(rows[8]["identity"].clone()).unwrap();
    model_workbench::replay_rule_setting(&document, &identity, &trace, None).unwrap();
    identity.parameter.as_mut().unwrap().value = model_workbench::Value::atom("Other", "Open");
    assert!(model_workbench::recreate_rule_setting(&document, &identity).is_err());
    assert_eq!(run(&["--json-v1"]).status.code(), Some(2));
    assert_eq!(run(&["--value", "Unknown"]).status.code(), Some(2));
    assert_eq!(run(&["--value", "Open"]).status.code(), Some(2));
    let left = run(&["--json", "--cell-work-limit", "10000", "--jobs", "1"]);
    let right = run(&["--json", "--cell-work-limit", "10000", "--jobs", "4"]);
    assert_eq!(left.status.code(), Some(1));
    assert_eq!(left.status, right.status);
    assert_eq!(left.stdout, right.stdout);
    let cutoff = run(&["--json", "--work-limit", "0"]);
    assert_eq!(cutoff.status.code(), Some(3));
    let cutoff: Value = serde_json::from_slice(&cutoff.stdout).unwrap();
    assert_eq!(cutoff["event_parameter"]["baseline_rows"], json!([5, 0]));
    assert!(
        cutoff["event_comparisons"]
            .as_array()
            .unwrap()
            .iter()
            .all(|comparison| comparison["assignments"]
                .as_array()
                .unwrap()
                .iter()
                .all(|assignment| assignment["outcome"] == "unresolved"))
    );
}

#[test]
fn final_replay_boundary_is_independent_of_worker_count() {
    for events in ["rain,wind", EVENTS] {
        let full: Value = serde_json::from_slice(&run(events, &["--json"]).stdout).unwrap();
        let end: u64 = full["charged_work"].as_str().unwrap().parse().unwrap();
        for limit in [end - 1, end, end + 1] {
            let budget = limit.to_string();
            // The larger matrix can fund two workers even one unit below completion.
            let cell = if events == EVENTS { (end - 1) / 2 } else { end };
            let cap = cell.to_string();
            let run_jobs = |jobs| {
                run(
                    events,
                    &[
                        "--json",
                        "--progress",
                        "--jobs",
                        jobs,
                        "--work-limit",
                        &budget,
                        "--cell-work-limit",
                        &cap,
                    ],
                )
            };
            let serial = run_jobs("1");
            let report: Value = serde_json::from_slice(&serial.stdout).unwrap();
            let group = &report["events"]["groups"][0];
            assert_eq!(group["complete"], limit >= end);
            assert_eq!(
                group["minimal_failing"].as_array().unwrap().len(),
                usize::from(limit >= end || events == EVENTS)
            );
            let rows = report["rows"].as_array().unwrap();
            let last = &rows.last().unwrap()["cells"][0];
            assert_eq!(last["status"], "violation");
            assert_eq!(
                last["evidence"]["status"],
                if limit < end {
                    "incomplete"
                } else {
                    "verified"
                }
            );
            let completed = rows.len();
            let verified = if events == EVENTS { 3 } else { 0 } + usize::from(limit >= end);
            let expected = format!(
                "sensitivity progress: processed={completed}/{completed} completed={completed} verified_replays={verified} work={}",
                report["charged_work"].as_str().unwrap()
            );
            let stderr = String::from_utf8_lossy(&serial.stderr);
            assert_eq!(stderr.lines().last(), Some(expected.as_str()));
            for jobs in ["2", "4", "8"] {
                let parallel = run_jobs(jobs);
                assert_eq!(parallel.status, serial.status);
                assert_eq!(parallel.stdout, serial.stdout);
                assert_eq!(parallel.stderr, serial.stderr);
            }
        }
    }
}

#[test]
fn non_directory_trace_destination_fails_before_search() {
    let root = tempfile::tempdir().unwrap();
    let occupied = root.path().join("existing-file");
    std::fs::write(&occupied, b"keep this file").unwrap();
    for path in [occupied.clone(), occupied.join("nested")] {
        let output = run(
            EVENTS,
            &[
                "--work-limit",
                "0",
                "--json",
                "--trace-dir",
                path.to_str().unwrap(),
            ],
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        let diagnostic = String::from_utf8(output.stderr).unwrap();
        assert!(
            diagnostic.contains("cannot prepare trace directory"),
            "{diagnostic}"
        );
        assert!(diagnostic.contains(path.to_str().unwrap()), "{diagnostic}");
    }
    assert_eq!(std::fs::read(occupied).unwrap(), b"keep this file");
}

#[test]
fn empty_trace_destination_does_not_save_in_the_current_directory() {
    let root = tempfile::tempdir().unwrap();
    let output = command(EVENTS)
        .current_dir(root.path())
        .args(["--trace-dir", ""])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains("requires a nonempty directory path"),
        "{diagnostic}"
    );
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
}
