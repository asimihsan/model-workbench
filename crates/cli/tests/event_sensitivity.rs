use std::process::{Command, Output};

use serde_json::{Value, json};

fn run(events: &str, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args([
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
        ])
        .args(flags)
        .output()
        .unwrap()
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
    let output = run(
        EVENTS,
        &["--json", "--trace-dir", root.path().to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema"], "model-workbench/event-sensitivity/v1");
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
        .arg(root.path().join(evidence["model_file"].as_str().unwrap()))
        .arg(root.path().join(evidence["trace_file"].as_str().unwrap()))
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
        &["--json-v1"],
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
            for jobs in ["2", "4", "8"] {
                let parallel = run_jobs(jobs);
                assert_eq!(parallel.status, serial.status);
                assert_eq!(parallel.stdout, serial.stdout);
            }
        }
    }
}
