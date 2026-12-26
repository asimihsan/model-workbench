use std::{fs, process::Command};

#[test]
#[cfg(feature = "owned-structural-solver")]
fn owned_check_reports_typed_configuration_and_bounded_phase_work() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("publishing.model");
    for (fact, expected, basis, code) in [
        ("ready", "holds", "solver_unsat_and_typed_facts_witness", 0),
        ("true", "violation", "typed_target_witness", 1),
        (
            "false",
            "no_admissible_configuration",
            "solver_facts_unsat",
            2,
        ),
    ] {
        fs::write(
            &file,
            format!(
                "model Publishing {{
                const ready: Bool
                fact Legal = {fact}
                invariant Valid = ready
                scenario S {{}}
                check Valid in S
            }}"
            ),
        )
        .unwrap();
        let check = |limit: &str| {
            let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("check")
                .arg(&file)
                .args([
                    "--scenario",
                    "S",
                    "--property",
                    "Valid",
                    "--solver",
                    "owned",
                    "--work-limit",
                    limit,
                    "--json",
                ])
                .output()
                .unwrap();
            let report: serde_json::Value =
                serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
                    panic!("{error}: {}", String::from_utf8_lossy(&output.stderr))
                });
            (output.status.code(), report)
        };
        let (status, report) = check("5000000");
        assert_eq!(status, Some(code));
        assert_eq!(report["outcome"], expected);
        assert_eq!(report["evidence_basis"], basis);
        assert_eq!(report["instance"].is_null(), code == 2);
        let (status, cutoff) = check("0");
        assert_eq!(status, Some(3));
        assert_eq!(cutoff["outcome"], "cutoff");
        assert!(cutoff["instance"].is_null());
        assert!(cutoff["target"].is_null());
    }
}

#[test]
fn accepted_json_request_reports_diagnostic_and_exact_limit() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("invalid.model");
    fs::write(&file, "invalid model").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&file)
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--solver",
            "owned",
            "--work-limit",
            "18446744073709551615",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["work_limit"], "18446744073709551615");
    assert!(report["outcome"].is_null());
    assert!(report["target"].is_null());
    if cfg!(feature = "owned-structural-solver") {
        assert_eq!(report["diagnostic"]["kind"], "input");
        assert!(report["source_sha256"].is_string());
    } else {
        assert_eq!(report["diagnostic"]["kind"], "unsupported");
    }
}
