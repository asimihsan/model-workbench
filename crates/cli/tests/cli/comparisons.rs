use std::fs;

use super::support::{LOCK, assert_run, batch_json, expecting, json_check, run};

#[test]
fn compare_runs_aligns_single_and_batch_checks_independently_of_row_order() {
    let dir = tempfile::tempdir().unwrap();
    let before_path = dir.path().join("before.json");
    let after_path = dir.path().join("after.json");
    let before = json_check(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--json-v1",
        ],
        0,
    );
    let after = run(&["check", LOCK, "--all", "--json-v1"]);
    fs::write(&before_path, serde_json::to_vec(&before).unwrap()).unwrap();
    fs::write(&after_path, &after.stdout).unwrap();
    let args = [
        "compare-runs",
        before_path.to_str().unwrap(),
        after_path.to_str().unwrap(),
    ];
    let initial = run(&args);
    assert_eq!(initial.status.code(), Some(0), "{:?}", initial.stderr);
    let text = String::from_utf8(initial.stdout.clone()).unwrap();
    assert!(
        text.contains(
            "scenario=\"Weak\" property=\"MutualExclusion\" comparison=matching_completed"
        )
    );
    assert!(text.contains("comparison=only_after"));

    let mut reordered: serde_json::Value = serde_json::from_slice(&after.stdout).unwrap();
    reordered["rows"].as_array_mut().unwrap().reverse();
    fs::write(&after_path, serde_json::to_vec(&reordered).unwrap()).unwrap();
    assert_eq!(run(&args).stdout, initial.stdout);

    let rows = reordered["rows"].as_array_mut().unwrap();
    let repeated = rows[0].clone();
    rows.push(repeated);
    reordered["totals"]["queries"] = serde_json::json!(rows.len().to_string());
    fs::write(&after_path, serde_json::to_vec(&reordered).unwrap()).unwrap();
    assert_run(&args, 2, &["duplicate scenario and property"]);
}

#[test]
fn compare_runs_distinguishes_cutoff_diagnostic_and_unknown_inventory() {
    let dir = tempfile::tempdir().unwrap();
    let completed = dir.path().join("completed.json");
    let partial = dir.path().join("partial.json");
    let unknown = dir.path().join("unknown.json");
    let malformed = dir.path().join("invalid.model");
    let args = [
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "MutualExclusion",
        "--json-v1",
    ];
    fs::write(&completed, run(&args).stdout).unwrap();
    fs::write(
        &partial,
        run(&[&args[..], &["--work-limit", "0"]].concat()).stdout,
    )
    .unwrap();
    fs::write(&malformed, "broken").unwrap();
    fs::write(
        &unknown,
        run(&["check", malformed.to_str().unwrap(), "--all", "--json-v1"]).stdout,
    )
    .unwrap();
    let completed = completed.to_str().unwrap();
    let partial = partial.to_str().unwrap();
    let unknown = unknown.to_str().unwrap();
    assert_run(
        &["compare-runs", completed, partial],
        0,
        &[
            "changed=options",
            "comparison=cutoff_after_completion before=holds after=cutoff",
        ],
    );
    assert_run(
        &["compare-runs", partial, completed],
        0,
        &["comparison=completed_after_cutoff before=cutoff after=holds"],
    );
    assert_run(
        &["compare-runs", partial, partial],
        0,
        &["comparison=matching_cutoff"],
    );
    assert_run(
        &["compare-runs", completed, unknown],
        0,
        &[
            "after_inventory=unknown",
            "after_setup=",
            "comparison=unknown_after",
        ],
    );

    let mut bad: serde_json::Value = serde_json::from_slice(&fs::read(completed).unwrap()).unwrap();
    bad["result"]["selection"]["scenario"] = serde_json::json!("wrong");
    fs::write(unknown, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert_run(
        &["compare-runs", completed, unknown],
        2,
        &["result selection disagrees"],
    );
    bad["schema"] = serde_json::json!("model-workbench/check/v2");
    fs::write(unknown, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert_run(
        &["compare-runs", completed, unknown],
        2,
        &["invalid result report"],
    );
}

#[test]
fn compare_runs_rejects_bad_projection_and_keeps_unknown_expectation_distinct() {
    let (dir, model) = expecting("expect found");
    let good = dir.path().join("good.json");
    let bad = dir.path().join("bad.json");
    let missing = dir.path().join("missing.model");
    let selector = ["--scenario", "S", "--property", "IsTrue", "--json-v1"];
    let checked = json_check(&[&["check", &model][..], &selector].concat(), 0);
    let failed = json_check(
        &[&["check", missing.to_str().unwrap()][..], &selector].concat(),
        2,
    );
    fs::write(&good, serde_json::to_vec(&checked).unwrap()).unwrap();
    fs::write(&bad, serde_json::to_vec(&failed).unwrap()).unwrap();
    let args = [
        "compare-runs",
        good.to_str().unwrap(),
        bad.to_str().unwrap(),
    ];
    let output = run(&args);
    assert_eq!(output.status.code(), Some(0), "{:?}", output.stderr);
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains("comparison=diagnostic before=found after=diagnostic"));
    assert!(!output.contains("changed=expectation"));

    for pointer in ["/request/options", "/result/selection/bindings"] {
        let mut malformed = checked.clone();
        *malformed.pointer_mut(pointer).unwrap() = serde_json::Value::Bool(true);
        fs::write(&bad, serde_json::to_vec(&malformed).unwrap()).unwrap();
        assert_run(&args, 2, &["invalid result report"]);
    }

    let mut batch = batch_json(&["check", &model, "--all"], 0);
    let invariant = batch["rows"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["query"]["kind"] == "invariant")
        .unwrap();
    invariant["result"]["verdict"] = serde_json::json!("instance-found");
    fs::write(&bad, serde_json::to_vec(&batch).unwrap()).unwrap();
    assert_run(&args, 2, &["verdict disagrees with query kind"]);
}

#[test]
fn compare_scenarios_shows_inherited_changes_and_checks_each_configuration() {
    const MODEL: &str = "examples/copied-logbook/copied_logbook.model";
    let dir = tempfile::tempdir().unwrap();
    let args = [
        "compare",
        MODEL,
        "--property",
        "NoPageSkipped",
        "--scenario",
        "TwoOfThree",
        "--scenario",
        "TwoOfThreeLostPage",
        "--scenario",
        "TwoOfThreeOvertaken",
        "--scenario",
        "AllFaults",
        "--trace-dir",
        dir.path().to_str().unwrap(),
    ];
    let output = run(&args);
    assert_eq!(output.status.code(), Some(0), "{:?}", output.stderr);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("baseline=\"TwoOfThree\""));
    assert!(text.contains("binding question before=TwoCopies after=AnyCopy"));
    assert!(text.contains("binding messengerCanFail before=false after=true"));
    assert!(text.contains("binding messengersCanOvertake before=false after=true"));

    for (index, scenario) in [
        "TwoOfThree",
        "TwoOfThreeLostPage",
        "TwoOfThreeOvertaken",
        "AllFaults",
    ]
    .into_iter()
    .enumerate()
    {
        let ordinary = run(&[
            "check",
            MODEL,
            "--scenario",
            scenario,
            "--property",
            "NoPageSkipped",
        ]);
        assert_eq!(ordinary.status.code(), Some(0));
        let ordinary = String::from_utf8(ordinary.stdout).unwrap();
        let result = ordinary
            .lines()
            .find(|line| line.starts_with("verdict="))
            .unwrap();
        let (verdict_and_stats, _) = result.split_once(" named_edges=").unwrap();
        assert!(text.contains(&format!("scenario={scenario:?} {verdict_and_stats}")));
        if index != 0 {
            let trace = dir
                .path()
                .join(format!("{:02}-{scenario}.trace.json", index + 1));
            assert_run(
                &["replay", MODEL, trace.to_str().unwrap()],
                0,
                &[&format!("scenario={scenario}")],
            );
        }
    }
}

#[test]
fn compare_scenarios_separates_unbound_values_and_unavailable_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("scopes.model");
    fs::write(
        &model,
        "model Inputs {
        enum Policy { unbound, Fixed }
        const policy: Policy
        const enabled: Bool
        var value: Bool
        init { value == enabled }
        invariant Safe = true
        temporal Recovery = always(true implies eventually(value == enabled))
        scenario Open {}
        scenario Inherited extends Open {}
        scenario Fixed extends Open { bind enabled = true bind policy = unbound }
        check Safe in Open
        check Safe in Inherited
        check Safe in Fixed
        check Recovery in Open
        check Recovery in Fixed
    }",
    )
    .unwrap();
    let model = model.to_str().unwrap();
    let args = ["compare", model, "--property", "Safe", "--scenario"];
    assert_run(
        &[
            &args[..],
            &["Open", "--scenario", "Inherited", "--scenario", "Fixed"],
        ]
        .concat(),
        0,
        &[
            "binding enabled=<unbound>",
            "differences=none",
            "binding enabled before=<unbound> after=true",
            "binding policy before=<unbound> after=unbound",
        ],
    );
    assert_run(
        &[&args[..], &["Unknown", "--scenario", "Fixed"]].concat(),
        2,
        &[
            "inputs=unavailable",
            "scenario=\"Fixed\" verdict=holds",
            "differences=unavailable",
        ],
    );
    assert_run(
        &[
            &args[..],
            &["Open", "--scenario", "Fixed", "--work-limit", "0"],
        ]
        .concat(),
        3,
        &[
            "scenario=\"Fixed\" verdict=cutoff",
            "binding enabled before=<unbound> after=true",
        ],
    );
    assert_run(
        &[
            "compare",
            model,
            "--property",
            "Recovery",
            "--scenario",
            "Open",
            "--scenario",
            "Fixed",
        ],
        0,
        &[
            "scenario=\"Open\" verdict=holds",
            "binding enabled=<unbound>",
            "scenario=\"Fixed\" verdict=holds",
            "binding policy before=<unbound> after=unbound",
        ],
    );
}
