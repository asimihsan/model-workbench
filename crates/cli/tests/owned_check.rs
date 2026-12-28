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
                    "--json-v1",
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
            "--json-v1",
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

#[cfg(feature = "owned-structural-solver")]
fn publishing_table(teams: usize, operations: usize, removed_rule: Option<usize>) -> String {
    let teams = ["News", "Books", "Sports", "Arts", "Science", "Travel"][..teams].join(", ");
    let operations =
        ["Publish", "Review", "Stage", "Archive", "Read", "Edit"][..operations].join(", ");
    let mut facts = String::new();
    for (index, (before, after)) in [("Publish", "Review"), ("Review", "Stage")]
        .into_iter()
        .enumerate()
    {
        if Some(index) != removed_rule {
            facts.push_str(&format!(
                "fact Rule{index} = all t in Team:
                    (Granted(t, {before}) in grants) implies (Granted(t, {after}) in grants)\n"
            ));
        }
    }
    format!(
        "model Publishing {{
            enum Team {{ {teams} }}
            enum Operation {{ {operations} }}
            enum Grant {{ Granted(Team, Operation) }}
            const grants: Set<Grant>
            {facts}
            invariant Valid = all t in Team:
                (Granted(t, Publish) in grants) implies (Granted(t, Stage) in grants)
            scenario S {{}}
            check Valid in S
        }}"
    )
}

#[test]
#[cfg(feature = "owned-structural-solver")]
fn check_solves_larger_access_tables_and_matches_the_small_oracle() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("publishing.model");
    for (teams, operations, removed_rule, code) in [
        (4, 4, None, 0),
        (6, 4, None, 0),
        (6, 6, None, 0),
        (4, 4, Some(0), 1),
        (4, 4, Some(1), 1),
    ] {
        fs::write(&file, publishing_table(teams, operations, removed_rule)).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
        command
            .arg("check")
            .arg(&file)
            .args(["--scenario", "S", "--property", "Valid"]);
        let report = command
            .args(["--solver", "owned", "--json-v1"])
            .output()
            .unwrap();
        assert_eq!(report.status.code(), Some(code), "{report:?}");
        let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
        assert_eq!(
            report["outcome"],
            if code == 0 { "holds" } else { "violation" }
        );
        assert!(report["instance"]["bindings"].is_array());
        assert_eq!(report["facts"].is_object(), code == 0);
        let used: u64 = ["target", "facts", "verification"]
            .into_iter()
            .filter_map(|phase| {
                report[phase]["used"]
                    .as_str()
                    .map(|used| used.parse::<u64>().unwrap())
            })
            .sum();
        assert!(
            used > 0
                && used
                    <= report["work_limit"]
                        .as_str()
                        .unwrap()
                        .parse::<u64>()
                        .unwrap()
        );

        if teams == 4 {
            let mut legal = 0;
            let mut violating = 0;
            for table in 0..(1_u32 << 16) {
                let row = |team: u32, operation: u32| table & (1 << (team * 4 + operation)) != 0;
                let allowed = (0..4).all(|team| {
                    (removed_rule == Some(0) || !row(team, 0) || row(team, 1))
                        && (removed_rule == Some(1) || !row(team, 1) || row(team, 2))
                });
                legal += usize::from(allowed);
                violating +=
                    usize::from(allowed && (0..4).any(|team| row(team, 0) && !row(team, 2)));
            }
            assert_eq!(
                (legal, violating),
                if code == 0 { (4096, 0) } else { (20736, 10736) }
            );
            let ordinary = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("check")
                .arg(&file)
                .args([
                    "--scenario",
                    "S",
                    "--property",
                    "Valid",
                    "--work-limit",
                    "2000000000",
                ])
                .output()
                .unwrap();
            assert_eq!(ordinary.status.code(), Some(code), "{ordinary:?}");
        }
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn checked_proof_export_and_replay_keep_the_two_phases_distinct() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("publishing.model");
    for (fact, phase, basis, status) in [
        (
            "allowed",
            "target",
            "checked_target_proof_and_typed_facts_witness",
            0,
        ),
        ("false", "facts", "checked_facts_proof", 2),
    ] {
        fs::write(
            &model,
            format!(
                "model Publishing {{
                const allowed: Bool fact Legal = {fact}
                invariant Valid = allowed scenario S {{}} check Valid in S
            }}"
            ),
        )
        .unwrap();
        let artifact = directory.path().join(format!("{phase}.proof.json"));
        let check = |work: &str| {
            Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("check")
                .arg(&model)
                .args([
                    "--scenario",
                    "S",
                    "--property",
                    "Valid",
                    "--solver",
                    "owned",
                    "--proof-work-limit",
                    work,
                    "--proof-out",
                ])
                .arg(&artifact)
                .arg("--json-v1")
                .output()
                .unwrap()
        };
        let interrupted = check("0");
        assert_eq!(interrupted.status.code(), Some(3), "{interrupted:?}");
        let failed: serde_json::Value = serde_json::from_slice(&interrupted.stdout).unwrap();
        assert_eq!(failed["proof"]["status"], "failed");
        assert_ne!(failed["evidence_basis"], basis);
        assert!(!artifact.exists());

        let checked = check("5000000");
        assert_eq!(checked.status.code(), Some(status), "{checked:?}");
        let checked: serde_json::Value = serde_json::from_slice(&checked.stdout).unwrap();
        assert_eq!(checked["proof"]["status"], "saved");
        assert_eq!(checked["proof"]["phase"], phase);
        assert_eq!(checked["evidence_basis"], basis);
        let replay = |selected_phase: &str, work: &str| {
            Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("replay-proof")
                .arg(&model)
                .arg(&artifact)
                .args([
                    "--scenario",
                    "S",
                    "--property",
                    "Valid",
                    "--phase",
                    selected_phase,
                    "--work-limit",
                    work,
                    "--json",
                ])
                .output()
                .unwrap()
        };
        let replayed = replay(phase, "5000000");
        assert_eq!(replayed.status.code(), Some(0), "{replayed:?}");
        let receipt: serde_json::Value = serde_json::from_slice(&replayed.stdout).unwrap();
        assert_eq!(receipt["status"], "verified");
        assert_eq!(receipt["work"], checked["proof"]["checker"]["used"]);
        assert_eq!(receipt["proof_sha256"], checked["proof"]["sha256"]);
        assert_eq!(receipt["source_sha256"], checked["source_sha256"]);
        assert_eq!(replay(phase, "0").status.code(), Some(3));
        let wrong = if phase == "target" { "facts" } else { "target" };
        assert_eq!(replay(wrong, "5000000").status.code(), Some(2));
        let sentinel = b"unrelated existing artifact";
        fs::write(&artifact, sentinel).unwrap();
        let collision = check("5000000");
        assert_eq!(collision.status.code(), Some(2));
        let rejected: serde_json::Value = serde_json::from_slice(&collision.stdout).unwrap();
        assert_eq!(rejected["proof"]["status"], "failed");
        assert_eq!(rejected["diagnostic"]["kind"], "input");
        assert_ne!(rejected["evidence_basis"], basis);
        assert_eq!(fs::read(&artifact).unwrap(), sentinel);
    }
}

#[test]
fn saved_proof_replay_reports_unavailable_or_oversized_input() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("publishing.model");
    let artifact = directory.path().join("proof.json");
    fs::write(
        &model,
        "model Publishing {
            const allowed: Bool fact Legal = allowed
            invariant Valid = allowed scenario S {} check Valid in S
        }",
    )
    .unwrap();
    // Use a sparse input so this check also covers the bounded reader without
    // requiring the test to allocate the oversized buffer.
    fs::File::create(&artifact)
        .unwrap()
        .set_len(model_workbench::satisfiability::STRUCTURAL_PROOF_BYTE_LIMIT as u64 + 1)
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay-proof")
        .arg(&model)
        .arg(&artifact)
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--phase",
            "target",
            "--json",
        ])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["status"], "unverified");
    assert!(report["proof_sha256"].is_null());
    if cfg!(feature = "owned-structural-solver") {
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(report["diagnostic"]["kind"], "cutoff");
        assert!(report["source_sha256"].is_string());
    } else {
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(report["diagnostic"]["kind"], "unsupported");
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn large_access_table_hold_retains_a_replayable_target_proof() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("publishing.model");
    let artifact = directory.path().join("publishing.proof.json");
    fs::write(&model, publishing_table(6, 6, None)).unwrap();

    let checked = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--solver",
            "owned",
            "--proof-out",
        ])
        .arg(&artifact)
        .arg("--json-v1")
        .output()
        .unwrap();
    assert!(checked.status.success(), "{checked:?}");
    let result: serde_json::Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(result["outcome"], "holds");
    assert_eq!(
        result["evidence_basis"],
        "checked_target_proof_and_typed_facts_witness"
    );
    assert_eq!(result["proof"]["phase"], "target");
    assert!(result["instance"]["bindings"].is_array());

    let replayed = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("replay-proof")
        .arg(&model)
        .arg(&artifact)
        .args([
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--phase",
            "target",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(replayed.status.success(), "{replayed:?}");
    let replay: serde_json::Value = serde_json::from_slice(&replayed.stdout).unwrap();
    assert_eq!(replay["status"], "verified");
    assert_eq!(replay["proof_sha256"], result["proof"]["sha256"]);
    assert_eq!(replay["work"], result["proof"]["checker"]["used"]);
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn proof_output_is_unavailable_for_a_witness_or_incomplete_search() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("publishing.model");
    let artifact = directory.path().join("proof.json");
    fs::write(
        &model,
        "model Publishing {
            const allowed: Bool
            invariant Valid = allowed scenario S {} check Valid in S
        }",
    )
    .unwrap();
    for (limit, code, verdict) in [("5000000", 1, "violation"), ("0", 3, "cutoff")] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .args([
                "--scenario",
                "S",
                "--property",
                "Valid",
                "--solver",
                "owned",
                "--work-limit",
                limit,
                "--proof-out",
            ])
            .arg(&artifact)
            .arg("--json-v1")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["outcome"], verdict);
        assert_eq!(report["proof"]["status"], "unavailable");
        assert!(!artifact.exists());
    }
}
