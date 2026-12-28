use std::{fs, path::PathBuf, process::Command};

use serde_json::Value;
use sha2::{Digest, Sha256};

#[test]
fn latest_json_saves_a_strictly_replayable_trace_and_preserves_the_verdict() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let model = root.join("examples/rack-failover/rack_failover.model");
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("trace.json");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .args(args)
            .output()
            .unwrap()
    };
    let model = model.to_str().unwrap();
    let check = |scenario, format, destination, extra: &[&str]| {
        let mut args = vec![
            "check",
            model,
            "--scenario",
            scenario,
            "--property",
            "Available",
            format,
            "--trace",
            destination,
        ];
        args.extend_from_slice(extra);
        let output = run(&args);
        let report: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {output:?}"));
        (output.status.code(), report)
    };
    let destination = trace.to_str().unwrap();
    let (code, first) = check("permissive", "--json", destination, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(first["schema"], "model-workbench/check/v2");
    assert_eq!(first["status"], "checked");
    assert_eq!(first["result"]["verdict"], "violation");
    assert_eq!(first["trace"]["status"], "saved");
    let bytes = fs::read(&trace).unwrap();
    assert_eq!(
        first["trace"]["sha256"],
        Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    assert!(run(&["replay", model, destination]).status.success());

    let legacy_trace = temp.path().join("legacy.json");
    let (code, _) = check(
        "permissive",
        "--json-v1",
        legacy_trace.to_str().unwrap(),
        &[],
    );
    assert_eq!(code, Some(1));
    assert_eq!(fs::read(&legacy_trace).unwrap(), bytes);

    let (code, collision) = check("permissive", "--json-v2", destination, &[]);
    assert_eq!(code, Some(2));
    assert_eq!(collision["result"], first["result"]);
    assert_eq!(collision["trace"]["status"], "failed");
    assert!(collision["trace"]["diagnostic"].is_object());
    assert_eq!(fs::read(&trace).unwrap(), bytes);

    for format in ["--json-v1", "--json-v2"] {
        fs::write(&trace, b"older bytes").unwrap();
        let (code, replaced) = check("permissive", format, destination, &["--replace-trace"]);
        assert_eq!(code, Some(1));
        assert_eq!(replaced["result"]["verdict"], "violation");
        // v1 nests the publication under evidence while v2 carries it on the envelope.
        let receipt = if format == "--json-v1" {
            &replaced["evidence"]["trace"]
        } else {
            &replaced["trace"]
        };
        assert_eq!(receipt["status"], "saved");
        assert_eq!(receipt["sha256"], first["trace"]["sha256"]);
        assert_eq!(fs::read(&trace).unwrap(), bytes);
    }

    // Use a copy so a broken implementation cannot modify the fixture.
    let copy = temp.path().join("input.model");
    let source = fs::read(model).unwrap();
    fs::write(&copy, &source).unwrap();
    let link = temp.path().join("hardlink.trace.json");
    fs::hard_link(&copy, &link).unwrap();
    for output in [&copy, &link] {
        let checked = run(&[
            "check",
            copy.to_str().unwrap(),
            "--scenario",
            "permissive",
            "--property",
            "Available",
            "--json",
            "--trace",
            output.to_str().unwrap(),
            "--replace-trace",
        ]);
        assert_eq!(checked.status.code(), Some(2), "{checked:?}");
        let receipt: Value = serde_json::from_slice(&checked.stdout).unwrap();
        assert_eq!(receipt["result"]["verdict"], "violation");
        assert_eq!(receipt["trace"]["status"], "failed");
        assert!(
            receipt["trace"]["diagnostic"]["message"]
                .as_str()
                .unwrap()
                .contains("aliases protected path")
        );
        assert_eq!(fs::read(output).unwrap(), source);
        assert_eq!(fs::read(&copy).unwrap(), source);
    }

    let absent = temp.path().join("absent.json");
    let (code, upheld) = check("guarded", "--json", absent.to_str().unwrap(), &[]);
    assert_eq!(code, Some(0));
    assert_eq!(upheld["result"]["verdict"], "holds");
    assert_eq!(upheld["trace"]["status"], "unavailable");
    let (code, cutoff) = check(
        "permissive",
        "--json",
        absent.to_str().unwrap(),
        &["--work-limit", "0"],
    );
    assert_eq!(code, Some(3));
    assert_eq!(cutoff["result"]["verdict"], "cutoff");
    assert_eq!(cutoff["trace"]["status"], "unavailable");
    assert!(!absent.exists());

    let batch = run(&[
        "check",
        model,
        "--all",
        "--json",
        "--trace",
        absent.to_str().unwrap(),
    ]);
    assert_eq!(batch.status.code(), Some(2));
    assert!(!absent.exists());
}

#[test]
fn v2_exports_a_fair_counterexample_with_its_lasso() {
    let model =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/fair-lock/fair_lock.model");
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("lasso.json");
    let check = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args([
            "--scenario",
            "Weak",
            "--property",
            "NoStarvation",
            "--json-v2",
            "--solver",
            "auto",
            "--trace",
        ])
        .arg(&trace)
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(1), "{check:?}");
    let report: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(report["trace"]["status"], "saved");
    assert_eq!(report["result"]["verdict"], "violation");
    assert!(report["result"]["evidence"]["lasso"].is_object());
    let payload = serde_json::to_vec(&report["result"]).unwrap();
    model_workbench_protocol::check::v2::CheckResultV2::decode(&payload).unwrap();
    let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay")
        .arg(&model)
        .arg(&trace)
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn each_check_only_publishes_the_artifact_supported_by_its_engine() {
    let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let temp = tempfile::tempdir().unwrap();
    for (file, scenario, property, code, expected) in [
        (
            "rack-failover/rack_failover.model",
            "permissive",
            "Available",
            1,
            ["saved", "unavailable"],
        ),
        (
            "structural-proof/publishing.model",
            "S",
            "Valid",
            0,
            ["unavailable", "saved"],
        ),
    ] {
        let trace = temp.path().join(format!("trace-{code}.json"));
        let proof = temp.path().join(format!("proof-{code}.json"));
        let solver = if code == 0 { "owned" } else { "auto" };
        let result = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(examples.join(file))
            .args([
                "--scenario",
                scenario,
                "--property",
                property,
                "--json",
                "--solver",
                solver,
                "--trace",
            ])
            .arg(&trace)
            .arg("--proof-out")
            .arg(&proof)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{result:?}");
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["trace"]["status"], expected[0]);
        assert_eq!(report["proof"]["status"], expected[1]);
        assert_eq!(trace.is_file(), expected[0] == "saved");
        assert_eq!(proof.is_file(), expected[1] == "saved");
    }
}
