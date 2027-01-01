use std::process::Command;

const CLI: &str = env!("CARGO_BIN_EXE_model-workbench");

#[test]
fn each_public_command_explains_itself_without_opening_inputs() {
    for (command, option) in [
        ("check", "--solver"),
        ("check-recording", "--recording"),
        ("check-recording", "--explain-path"),
        ("review", "verify"),
        ("compare", "--scenario"),
        ("compare-runs", "<BEFORE> <AFTER>"),
        ("contrast", "--mode"),
        ("enumerate", "--after"),
        ("sensitivity", "--events"),
        ("refine", "--abstract-scenario"),
        ("replay-refinement", "EVIDENCE"),
        ("replay-proof", "--phase"),
        ("replay", "--explain-guards"),
        ("bundle", "<MANIFEST> <ENTRY>"),
        ("quality", "<MODEL> <MANIFEST>"),
        ("inspect-property", "--influence"),
        ("fairness", "--reuse-graph"),
    ] {
        for flag in ["--help", "-h"] {
            let output = Command::new(CLI).args([command, flag]).output().unwrap();
            assert!(output.status.success(), "{command}: {output:?}");
            assert!(output.stderr.is_empty(), "{command}: {output:?}");
            let text = String::from_utf8(output.stdout).unwrap();
            let usage = text.split("Examples:").next().unwrap();
            let forms = usage
                .lines()
                .map(|line| line.strip_prefix("Usage: ").unwrap_or(line))
                .filter(|line| line.starts_with("model-workbench "));
            let forms: Vec<_> = forms.collect();
            assert!(!forms.is_empty(), "{command}: {text}");
            assert!(
                forms
                    .iter()
                    .all(|line| line.split_whitespace().nth(1) == Some(command)),
                "{command}: {text}"
            );
            assert!(text.contains(option), "{command}: {text}");
        }
    }
    let output = Command::new(CLI)
        .args(["unknown", "--help"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn nested_and_model_help_resolve_before_file_access() {
    for flag in ["-h", "--help"] {
        for (args, usage) in [
            (
                ["check", "absent.model", flag],
                "Usage: model-workbench check [OPTIONS] <MODEL>",
            ),
            (
                ["review", "verify", flag],
                "Usage: model-workbench review verify [OPTIONS] <MODEL> <INVENTORY> <REVIEW>",
            ),
            (
                ["skill", "write", flag],
                "Usage: model-workbench skill write [OPTIONS] <DIR>",
            ),
            (
                ["compare", "absent.model", flag],
                "Usage: model-workbench compare",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let output = Command::new(CLI)
                .current_dir(dir.path())
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
            assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
            let help = String::from_utf8(output.stdout).unwrap();
            assert!(help.contains(usage), "{help}");
            if args[0] == "review" {
                assert!(!help.contains("model-workbench review draft"));
            }
            if args[0] == "skill" {
                assert!(!help.contains("model-workbench skill show"));
            }
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
        for args in [
            ["check", "--trace", flag],
            ["review", "unknown", flag],
            ["review", "verify MODEL", flag],
            ["skill", "write DIR", flag],
            ["unknown", "absent.model", flag],
        ] {
            let output = Command::new(CLI).args(args).output().unwrap();
            assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
            assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        }
    }
}

#[test]
fn check_help_explains_query_selection_and_worker_bounds() {
    for flag in ["--help", "-h"] {
        let output = Command::new(CLI).args(["check", flag]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(
            help.contains("--scenario NAME and --property NAME, or use --all"),
            "{help}"
        );
        assert!(help.contains("Accepts 1 to 8; defaults to 1"), "{help}");
    }
}

#[test]
fn sharing_visibility_matches_the_build() {
    let output = Command::new(CLI)
        .args(["check", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let scoped = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        scoped.contains("--share-safety"),
        cfg!(feature = "shared-safety-study")
    );
    assert_eq!(
        scoped.contains("possible values: auto, exhaustive, owned"),
        cfg!(feature = "owned-structural-solver")
    );
    if !cfg!(feature = "shared-safety-study") {
        let output = Command::new(CLI)
            .args(["check", "absent.model", "--all", "--share-safety"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("shared-safety-study"));
    }
}

#[test]
fn root_help_fits_an_eighty_column_terminal() {
    let output = Command::new(CLI)
        .env("COLUMNS", "80")
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    let root = String::from_utf8(output.stdout).unwrap();
    let commands = root
        .split("Commands:\n")
        .nth(1)
        .unwrap()
        .split("\n\n")
        .next()
        .unwrap();
    let names: std::collections::BTreeSet<_> = commands
        .lines()
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(names.len(), 17, "{root}");
    assert_eq!(names.len(), commands.lines().count(), "{root}");
    assert!(root.lines().all(|line| line.len() <= 80), "{root}");
}

#[test]
fn help_explains_proof_availability_and_skill_actions() {
    for args in [&["--help"][..], &["replay-proof", "--help"]] {
        let output = Command::new(CLI).args(args).output().unwrap();
        assert!(output.status.success());
        let help = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            help.contains("Unavailable without the owned-structural-solver feature"),
            !cfg!(feature = "owned-structural-solver")
        );
    }
    let proof = Command::new(CLI)
        .args(["replay-proof", "--help"])
        .output()
        .unwrap();
    let help = String::from_utf8(proof.stdout).unwrap();
    assert!(
        help.contains("counterexample or matching instance"),
        "{help}"
    );
    let output = Command::new(CLI)
        .args(["skill", "show", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("model-workbench skill show"));
    assert!(!help.contains("--force"));
}
