use std::{fs, process::Command};

use model_workbench_protocol::enumeration::{Report, schema};
use serde_json::{Value, json};

#[test]
fn enumerate_writes_source_bound_files_and_resumes_the_page() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("pages.model");
    fs::write(
        &model,
        "model Pages { const x: Bool const y: Bool predicate P = true scenario S {} find instance P in S }",
    ).unwrap();
    let exported = serde_json::to_value(schema()).unwrap();
    let validator = jsonschema::draft202012::new(&exported).unwrap();
    let invoke = |extra: &[&std::ffi::OsStr], expected_code| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("enumerate")
            .arg(&model)
            .args(["--scenario", "S", "--property", "P", "--limit", "2"])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected_code), "{output:?}");
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            serde_json::to_value(Report::decode(&output.stdout).unwrap()).unwrap(),
            value
        );
        validator.validate(&value).unwrap();
        value
    };
    let first_dir = directory.path().join("first");
    let first = invoke(&["--out-dir".as_ref(), first_dir.as_os_str()], 0);
    assert_eq!(first["schema"], "model-workbench/enumeration/v1");
    assert_eq!(first["coverage"], "labeled");
    assert_eq!(first["status"], "more");
    assert_eq!(first["configurations"].as_array().unwrap().len(), 2);
    let last = first_dir.join("instance-002.json");
    let cursor: Value = serde_json::from_slice(&fs::read(&last).unwrap()).unwrap();
    assert_eq!(cursor, first["configurations"][1]["artifact"]);
    let next = invoke(&["--after".as_ref(), last.as_os_str()], 0);
    assert_eq!(next["status"], "exhausted");
    assert_eq!(next["configurations"].as_array().unwrap().len(), 2);
    assert_ne!(next["configurations"][0]["artifact"], cursor);

    let cutoff = invoke(&["--work-limit".as_ref(), "0".as_ref()], 3);
    assert_eq!(cutoff["status"], "cutoff");
    assert_eq!(cutoff["configurations"], json!([]));

    let mut false_no_instance = cutoff.clone();
    false_no_instance["status"] = json!("no_instance");
    let mut false_exhaustion = cutoff;
    false_exhaustion["status"] = json!("exhausted");
    let mut wrong_candidate_count = first.clone();
    wrong_candidate_count["candidates_started"] = json!("0");
    let mut wrong_work = first.clone();
    wrong_work["work"] = json!("0");
    let mut another_scenario = first.clone();
    another_scenario["configurations"][0]["artifact"]["payload"]["origin_scenario"] =
        json!("Other");
    let mut positional_artifact = first.clone();
    let artifact = &mut positional_artifact["configurations"][0]["artifact"];
    *artifact = json!([artifact["version"], artifact["sha256"], artifact["payload"]]);
    let mut repeated = first;
    let bindings =
        repeated["configurations"][0]["artifact"]["payload"]["instance"]["bindings"].clone();
    repeated["configurations"][1]["artifact"]["payload"]["instance"]["bindings"] = bindings;
    fs::write(
        &model,
        "model NoMatch { const x: Bool predicate P = false scenario S {} find instance P in S }",
    )
    .unwrap();
    let no_match = invoke(&[], 0);
    assert_eq!(no_match["status"], "exhausted");
    assert_eq!(no_match["admissible_instances"], "2");
    assert_eq!(no_match["configurations"], json!([]));

    fs::write(
        &model,
        "model NoLegal { const x: Bool fact Impossible = x and not x predicate P = true scenario S {} find instance P in S }",
    )
    .unwrap();
    let no_instance = invoke(&[], 0);
    assert_eq!(no_instance["status"], "no_instance");
    assert_eq!(no_instance["admissible_instances"], "0");

    for malformed in [
        false_exhaustion,
        false_no_instance,
        wrong_candidate_count,
        wrong_work,
        another_scenario,
        positional_artifact,
        repeated,
    ] {
        assert!(Report::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
    }
}

#[test]
fn invalid_page_limits_fail_before_opening_the_model() {
    for limit in ["0", "129", "18446744073709551616"] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .args([
                "enumerate",
                "absent.model",
                "--scenario",
                "S",
                "--property",
                "P",
                "--limit",
                limit,
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("--limit requires an integer from 1 to 128"),
            "{output:?}"
        );
    }

    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args([
            "enumerate",
            "absent.model",
            "--scenario",
            "S",
            "--property",
            "P",
            "--limit",
            "128",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("absent.model"), "{diagnostic}");
    assert!(!diagnostic.contains("--limit"), "{diagnostic}");
}
