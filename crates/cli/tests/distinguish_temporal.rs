use std::process::Command;

use model_workbench_protocol::contrast::distinguish_temporal::{Finding, Report};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/outcome-inventory/service_desk_closure.model"
);

fn run(flags: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args([
            "contrast",
            MODEL,
            "--mode",
            "distinguish-temporal",
            "--property",
            "NextCustomerServed",
            "--baseline",
            "TryFirst",
            "--alternative",
            "Flexible",
        ])
        .args(flags)
        .output()
        .unwrap()
}

#[test]
fn distinguishes_the_retry_loop_and_saves_both_checked_failures() {
    let root = tempfile::tempdir().unwrap();
    let traces = root.path().join("nested").join("traces");
    let output = run(&["--json", "--trace-dir", traces.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report = Report::decode(&output.stdout).unwrap();
    let Finding::Distinguished {
        witness,
        verification,
    } = &report.result
    else {
        panic!("expected verified distinction");
    };
    assert_eq!(
        witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["receiveReplacement", "tryReplacement"]
    );
    let alternative = verification.alternative.as_ref().unwrap();
    assert_eq!(alternative.result.as_ref().unwrap()["verdict"], "violation");
    assert!(report.progress.as_ref().unwrap().shared_lassos.0 > 0);

    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let schema = schemars::schema_for!(Report<'static>);
    let schema = serde_json::to_value(&schema).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    jsonschema::draft202012::new(&schema)
        .unwrap()
        .validate(&value)
        .unwrap();
    assert_eq!(
        value["result"]["verification"]["assessment"]["disposition"],
        "excluded_by_fairness"
    );
    let mut altered_witness = value.clone();
    altered_witness["result"]["witness"]["steps"][0]["action"] = json!("different");
    let altered_witness = Report::decode(&serde_json::to_vec(&altered_witness).unwrap()).unwrap();
    for (filename, scenario) in [
        ("01-baseline.trace.json", "TryFirst"),
        ("02-alternative.trace.json", "Flexible"),
    ] {
        let trace = traces.join(filename);
        let document = model_workbench::prepare(&std::fs::read_to_string(MODEL).unwrap()).unwrap();
        let bytes = std::fs::read(&trace).unwrap();
        let replay = model_workbench::replay(&document, &bytes, None).unwrap();
        assert_eq!(replay.selection.scenario, scenario);
        if scenario == "Flexible" {
            assert_eq!(replay.witness.steps[0].action, "closeDesk");
        } else {
            assert_eq!(&replay.witness, witness.as_ref());
            let sha256: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let lasso = replay.lasso.as_ref().unwrap();
            assert!(report.matches_replayed_baseline(
                document.source_sha256(),
                &replay.selection,
                &sha256,
                &replay.witness,
                lasso
            ));
            assert!(!altered_witness.matches_replayed_baseline(
                document.source_sha256(),
                &replay.selection,
                &sha256,
                &replay.witness,
                lasso
            ));
        }
    }
    for index in 0..7 {
        let mut altered = value.clone();
        match index {
            0 => altered["loop_limit"] = json!("1"),
            1 => altered["alternative"] = json!("TryFirst"),
            2 => altered["progress"]["search_work"] = json!("999999999999"),
            3 => altered["result"]["witness"]["steps"][1]["destination"] = json!([]),
            4 => {
                altered["result"]["verification"]["alternative"]["result"]["selection"]["scenario"] =
                    json!("TryFirst")
            }
            5 => altered["prefix_limit"] = json!("64"),
            _ => altered["value_limit"] = json!("0"),
        }
        assert!(Report::decode(&serde_json::to_vec(&altered).unwrap()).is_err());
    }
    let repeated = run(&["--json", "--trace-dir", traces.to_str().unwrap()]);
    assert_eq!(repeated.status.code(), Some(2), "{repeated:?}");
    let repeated: Value = serde_json::from_slice(&repeated.stdout).unwrap();
    assert_eq!(
        repeated["result"]["verification"]["baseline"]["replay"]["publication"]["status"],
        "failed"
    );
}

#[test]
fn bounds_and_resource_cutoffs_are_distinct() {
    let limited = run(&["--json", "--loop-limit", "1"]);
    assert_eq!(limited.status.code(), Some(0), "{limited:?}");
    assert!(matches!(
        Report::decode(&limited.stdout).unwrap().result,
        Finding::BoundsReached {}
    ));
    for flags in [["--work-limit", "0"], ["--value-limit", "0"]] {
        let stopped = run(&["--json", flags[0], flags[1]]);
        assert_eq!(stopped.status.code(), Some(3), "{stopped:?}");
        assert!(matches!(
            Report::decode(&stopped.stdout).unwrap().result,
            Finding::Cutoff { .. }
        ));
    }
    for illegal in [
        ["--pair-limit", "1"],
        ["--loop-limit", "0"],
        ["--prefix-limit", "100"],
    ] {
        let invalid = run(&illegal);
        assert_eq!(invalid.status.code(), Some(2), "{invalid:?}");
    }
    let text = String::from_utf8(run(&[]).stdout).unwrap();
    assert!(text.contains("Verified a distinguishing baseline lasso."));
    assert!(text.contains("alternative verdict=violation"), "{text}");
}
