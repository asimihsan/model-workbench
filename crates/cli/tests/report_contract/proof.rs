use std::{fs, process::Command};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::run_v2;

#[test]
fn v2_publishes_and_replays_the_original_proof_without_changing_the_check() {
    use std::path::PathBuf;

    let examples =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural-proof");
    let temporary = tempfile::tempdir().unwrap();
    for (model, solver, phase, expected_exit) in [
        ("publishing.model", "auto", "target", 0),
        ("inconsistent.model", "owned", "facts", 2),
    ] {
        let model = examples.join(model);
        let proof = temporary.path().join(format!("{phase}.proof.json"));
        let original = run_v2(&model, &["--solver", solver], expected_exit);
        assert!(original.get("proof").is_none());
        let with_output = ["--solver", solver, "--proof-out", proof.to_str().unwrap()];
        let saved = run_v2(&model, &with_output, expected_exit);
        assert_eq!(saved["result"], original["result"]);
        assert_eq!(saved["proof"]["status"], "saved");
        assert_eq!(saved["proof"]["phase"], phase);
        let bytes = fs::read(&proof).unwrap();
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(saved["proof"]["sha256"], digest);
        let artifact: Value = serde_json::from_slice(&bytes).unwrap();
        let run = &artifact["payload"]["run"];
        let work = &saved["result"]["evidence"]["work"];
        assert_eq!(run["search_work_limit"], work[phase]["limit"]);
        assert_eq!(run["search_work_used"], work[phase]["used"]);
        assert_eq!(
            run["checker_work_limit"],
            work["proof_verification"]["limit"]
        );
        assert_eq!(run["checker_work_used"], work["proof_verification"]["used"]);

        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("replay-proof")
            .arg(&model)
            .arg(&proof)
            .args([
                "--scenario",
                "S",
                "--property",
                "Valid",
                "--phase",
                phase,
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let replay: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(replay["status"], "verified");

        let collision = run_v2(&model, &with_output, 2);
        assert_eq!(collision["result"], original["result"]);
        assert_eq!(collision["proof"]["status"], "failed");
        assert_eq!(collision["proof"]["phase"], phase);
        assert!(collision["proof"]["diagnostic"]["message"].is_string());
        assert_eq!(fs::read(proof).unwrap(), bytes);
    }

    let no_proof = temporary.path().join("cutoff.proof.json");
    let cutoff = run_v2(
        &examples.join("publishing.model"),
        &[
            "--solver",
            "auto",
            "--work-limit",
            "0",
            "--proof-out",
            no_proof.to_str().unwrap(),
        ],
        3,
    );
    assert_eq!(cutoff["result"]["verdict"], "cutoff");
    assert_eq!(cutoff["proof"]["status"], "unavailable");
    assert!(!no_proof.exists());
}
