use std::{fs, path::Path, process::Command};

use serde_json::Value;
use sha2::{Digest, Sha256};

const SOURCE: &str = "model Assignment {
    const ready: Bool
    fact Legal = ready
    predicate Ready = ready
    invariant Valid = ready
    scenario S {}
    find instance Ready in S
    check Valid in S
}";

fn check(model: &Path, options: &[&str], exit: i32) -> (Value, Vec<u8>) {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(model)
        .args(["--scenario", "S"])
        .args(options)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    (
        serde_json::from_slice(&output.stdout).unwrap(),
        output.stdout,
    )
}

#[test]
fn latest_json_preserves_fact_checked_configurations_and_offline_diagnostics() {
    let temporary = tempfile::tempdir().unwrap();
    let model = temporary.path().join("assignment.model");
    fs::write(&model, SOURCE).unwrap();
    let instance = temporary.path().join("instance.json");
    let options = [
        "--property",
        "Ready",
        "--json",
        "--instance-out",
        instance.to_str().unwrap(),
    ];
    let (saved, before) = check(&model, &options, 0);
    assert_eq!(saved["result"]["verdict"], "instance_found");
    assert_eq!(saved["configuration"]["status"], "saved");
    let bytes = fs::read(&instance).unwrap();
    assert_eq!(
        saved["configuration"]["sha256"],
        Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );

    let legacy = temporary.path().join("legacy.json");
    check(
        &model,
        &[
            "--property",
            "Ready",
            "--json-v1",
            "--instance-out",
            legacy.to_str().unwrap(),
        ],
        0,
    );
    assert_eq!(fs::read(legacy).unwrap(), bytes);
    check(
        &model,
        &[
            "--property",
            "Valid",
            "--json-v1",
            "--instance",
            instance.to_str().unwrap(),
        ],
        0,
    );

    let (collision, after) = check(&model, &options, 2);
    assert_eq!(collision["result"], saved["result"]);
    assert_eq!(collision["configuration"]["status"], "failed");
    assert_eq!(bytes, fs::read(&instance).unwrap());
    let before_path = temporary.path().join("before.json");
    let after_path = temporary.path().join("after.json");
    fs::write(&before_path, before).unwrap();
    fs::write(&after_path, after).unwrap();
    let compare = || {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("compare-runs")
            .args([&before_path, &after_path])
            .output()
            .unwrap()
    };
    let comparison = compare();
    assert!(comparison.status.success(), "{comparison:?}");
    let rendered = String::from_utf8(comparison.stdout).unwrap();
    assert!(rendered.contains("after_diagnostic="));
    assert!(!rendered.contains("before_diagnostic="));

    let mut invalid = saved.clone();
    invalid["result"]["instance"] = Value::Null;
    fs::write(&after_path, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let rejected = compare();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("configuration publication disagrees")
    );

    let absent = temporary.path().join("absent.json");
    let (cutoff, _) = check(
        &model,
        &[
            "--property",
            "Ready",
            "--json",
            "--work-limit",
            "0",
            "--instance-out",
            absent.to_str().unwrap(),
        ],
        3,
    );
    assert_eq!(cutoff["result"]["verdict"], "cutoff");
    assert_eq!(cutoff["configuration"]["status"], "unavailable");
    assert!(!absent.exists());

    let inconsistent = temporary.path().join("inconsistent.model");
    fs::write(
        &inconsistent,
        SOURCE.replace("fact Legal = ready", "fact Legal = false"),
    )
    .unwrap();
    let (no_instance, _) = check(
        &inconsistent,
        &[
            "--property",
            "Ready",
            "--json",
            "--instance-out",
            absent.to_str().unwrap(),
        ],
        2,
    );
    assert_eq!(
        no_instance["result"]["verdict"],
        "no_admissible_configuration"
    );
    assert_eq!(no_instance["configuration"]["status"], "unavailable");
    assert!(!absent.exists());

    let mut fabricated = no_instance;
    fabricated["configuration"] = saved["configuration"].clone();
    fabricated["result"]["instance"] = saved["result"]["instance"].clone();
    fs::write(&after_path, serde_json::to_vec(&fabricated).unwrap()).unwrap();
    let rejected = compare();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("configuration publication disagrees")
    );
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn the_owned_solver_can_save_the_typed_facts_witness_separately_from_the_proof() {
    let temporary = tempfile::tempdir().unwrap();
    let model = temporary.path().join("assignment.model");
    fs::write(&model, SOURCE).unwrap();
    let instance = temporary.path().join("facts.json");
    let proof = temporary.path().join("proof.json");
    let (report, _) = check(
        &model,
        &[
            "--property",
            "Valid",
            "--json",
            "--solver",
            "owned",
            "--instance-out",
            instance.to_str().unwrap(),
            "--proof-out",
            proof.to_str().unwrap(),
        ],
        0,
    );
    assert_eq!(report["result"]["verdict"], "holds");
    assert_eq!(report["proof"]["status"], "saved");
    assert_eq!(report["proof"]["phase"], "target");
    assert_eq!(report["configuration"]["status"], "saved");
    let (pinned, _) = check(
        &model,
        &[
            "--property",
            "Valid",
            "--json-v1",
            "--instance",
            instance.to_str().unwrap(),
        ],
        0,
    );
    assert_eq!(pinned["result"]["verdict"], "holds");
}

#[test]
fn replacement_cannot_share_an_output_path_with_a_configuration() {
    let temporary = tempfile::tempdir().unwrap();
    let model = temporary.path().join("assignment.model");
    fs::write(&model, SOURCE).unwrap();
    let output = temporary.path().join("artifact.json");
    let same_output = temporary.path().join(".").join("artifact.json");
    for format in ["--json-v1", "--json"] {
        let (report, _) = check(
            &model,
            &[
                "--property",
                "Ready",
                format,
                "--trace",
                output.to_str().unwrap(),
                "--replace-trace",
                "--instance-out",
                same_output.to_str().unwrap(),
            ],
            2,
        );
        assert!(report["result"].is_null());
        assert!(
            report["diagnostic"]["message"]
                .as_str()
                .unwrap()
                .contains("aliases protected path")
        );
        assert!(!output.exists());
    }
}
