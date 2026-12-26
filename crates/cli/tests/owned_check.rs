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
            .args(["--solver", "owned", "--json"])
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
