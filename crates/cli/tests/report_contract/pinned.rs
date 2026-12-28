use std::{fs, path::Path, process::Command};

use serde_json::Value;

const SOURCE: &str = "model Pins {
    const allowed: Bool
    const audited: Bool
    predicate Ready = allowed and audited
    invariant Valid = allowed
    scenario S {}
    scenario Denied extends S { bind allowed = false }
    find instance Ready in S
    check Valid in S expect violation
    check Valid in Denied
}";

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
}

fn check(model: &Path, scenario: &str, property: &str, args: &[&str], exit: i32) -> Value {
    let output = cli()
        .arg("check")
        .arg(model)
        .args(["--scenario", scenario, "--property", property])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn v2_pinned_checks_keep_input_and_scope_separate_from_unpinned_results() {
    let temporary = tempfile::tempdir().unwrap();
    let model = temporary.path().join("pins.model");
    fs::write(&model, SOURCE).unwrap();
    let path = temporary.path().join("instance.json");
    let path = path.to_str().unwrap();
    let saved = check(&model, "S", "Ready", &["--json", "--instance-out", path], 0);
    let all = check(&model, "S", "Valid", &["--json"], 0);
    assert_eq!(all["result"]["verdict"], "violation");
    assert_eq!(all["result"]["judgement"], "met");
    assert!(all["request"].get("pinned").is_none());

    let latest = check(
        &model,
        "S",
        "Valid",
        &["--json", "--instance", path, "--solver", "auto"],
        0,
    );
    assert_eq!(latest["result"]["verdict"], "holds");
    assert_eq!(latest["result"]["expectation"], Value::Null);
    assert_eq!(latest["result"]["judgement"], Value::Null);
    assert_eq!(latest["result"]["solver"]["selected"], "exhaustive");
    assert_eq!(latest["result"]["solver"]["reason"], "pinned_configuration");
    assert_eq!(
        latest["request"]["pinned"]["instance"],
        saved["result"]["instance"]
    );

    let cutoff = check(
        &model,
        "S",
        "Valid",
        &["--json-v2", "--instance", path, "--work-limit", "0"],
        3,
    );
    assert_eq!(cutoff["result"]["verdict"], "cutoff");
    assert_eq!(cutoff["request"]["pinned"], latest["request"]["pinned"]);
    for checked in [&latest, &cutoff] {
        let payload = serde_json::to_vec(&checked["result"]).unwrap();
        model_workbench_protocol::check::v2::CheckResultV2::decode(&payload).unwrap();
    }
    let conflict = check(
        &model,
        "Denied",
        "Valid",
        &["--json", "--instance", path],
        2,
    );
    assert_eq!(conflict["status"], "error");
    assert_eq!(conflict["request"]["pinned"], latest["request"]["pinned"]);

    let different_source = temporary.path().join("different.model");
    fs::write(&different_source, format!("{SOURCE}\n")).unwrap();
    let changed = check(
        &different_source,
        "S",
        "Valid",
        &["--json", "--instance", path],
        2,
    );
    assert_eq!(changed["status"], "error");
    assert_eq!(changed["request"]["pinned"]["instance"], Value::Null);
    assert!(
        changed["diagnostic"]["message"]
            .as_str()
            .unwrap()
            .contains("source digest")
    );

    let unsupported = cli()
        .arg("check")
        .arg(&model)
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--json",
            "--instance",
            path,
            "--solver",
            "owned",
        ])
        .output()
        .unwrap();
    assert_eq!(unsupported.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&unsupported.stderr).contains("--instance cannot be combined"));
}

#[test]
fn compare_runs_preserves_pinned_identity_and_checks_the_reported_instance() {
    let temporary = tempfile::tempdir().unwrap();
    let model = temporary.path().join("pins.model");
    fs::write(&model, SOURCE).unwrap();
    let instance = temporary.path().join("instance.json");
    let path = instance.to_str().unwrap();
    check(&model, "S", "Ready", &["--json", "--instance-out", path], 0);
    let old = check(&model, "S", "Ready", &["--json-v1", "--instance", path], 0);
    let current = check(&model, "S", "Ready", &["--json", "--instance", path], 0);
    let before = temporary.path().join("before.json");
    let after = temporary.path().join("after.json");
    fs::write(&before, serde_json::to_vec(&old).unwrap()).unwrap();
    let compare = |report: &Value| {
        fs::write(&after, serde_json::to_vec(report).unwrap()).unwrap();
        cli()
            .arg("compare-runs")
            .args([&before, &after])
            .output()
            .unwrap()
    };
    let matched = compare(&current);
    assert!(matched.status.success(), "{matched:?}");
    let text = String::from_utf8(matched.stdout).unwrap();
    assert!(text.contains("comparison=matching_completed"));
    assert!(!text.contains("changed="), "{text}");

    let mut reordered = current.clone();
    reordered["request"]["pinned"]["instance"]["bindings"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert_eq!(compare(&reordered).status.code(), Some(2));
    let mut stripped = current.clone();
    stripped["request"]
        .as_object_mut()
        .unwrap()
        .remove("pinned");
    assert_eq!(compare(&stripped).status.code(), Some(2));

    let holds = check(&model, "S", "Valid", &["--json", "--instance", path], 0);
    let mut wrong_scope = holds.clone();
    wrong_scope["request"]["pinned"]["instance"]["scope"]["Wrong"] = serde_json::json!(["x"]);
    assert_eq!(compare(&wrong_scope).status.code(), Some(2));
    let mut judged = holds;
    judged["result"]["judgement"] = serde_json::json!("met");
    assert_eq!(compare(&judged).status.code(), Some(2));

    let mut damaged = current;
    damaged["request"]["pinned"]["instance"]["bindings"][0]["value"] =
        serde_json::json!({"kind": "bool", "value": false});
    let rejected = compare(&damaged);
    assert_eq!(rejected.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("v2 pinned result disagrees"));
}
