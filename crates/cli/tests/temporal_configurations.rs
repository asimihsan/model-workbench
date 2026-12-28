use std::{fs, process::Command};

use serde_json::Value;

#[test]
fn single_and_batch_temporal_checks_agree_on_unbound_configurations() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("free_world.model");
    fs::write(
        &model,
        include_str!("../../workbench/tests/fixtures/free_world.model"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let batch = run(&["--all"]);
    for scenario in ["WithRule", "WithoutRule"] {
        let single = run(&["--scenario", scenario, "--property", "Arrives"]);
        let row = batch["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| {
                row["query"]["scenario"] == scenario && row["query"]["property"] == "Arrives"
            })
            .unwrap();
        assert_eq!(row["result"], single["result"]);
        assert!(row["result"].is_object());
    }
}
