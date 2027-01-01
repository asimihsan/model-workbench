use std::{
    collections::BTreeSet,
    path::Path,
    process::{Command, Output},
};

use serde::Deserialize;

const CLI: &str = env!("CARGO_BIN_EXE_model-workbench");
const FLAG: &str = "--capabilities-json";
type Probe<'a> = (&'a str, &'a [&'a str], i32, &'a str);

#[derive(Deserialize)]
struct Inventory {
    schema: String,
    revision: Option<String>,
    leaves: Vec<Leaf>,
}

#[derive(Deserialize)]
struct Leaf {
    path: String,
    options: BTreeSet<String>,
}

fn run(dir: &Path, arguments: &[&str]) -> Output {
    Command::new(CLI)
        .current_dir(dir)
        .args(arguments)
        .output()
        .unwrap()
}

fn read_inventory(dir: &Path) -> (String, Inventory) {
    let output = run(dir, &[FLAG]);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let inventory: Inventory = serde_json::from_str(&text).unwrap();
    (text, inventory)
}

#[test]
fn executable_inventory_is_stable_and_matches_public_help() {
    let dir = tempfile::tempdir().unwrap();
    let (output, inventory) = read_inventory(dir.path());
    assert_eq!(output.lines().count(), 1, "{output}");
    assert_eq!(output, read_inventory(dir.path()).0);
    assert_eq!(inventory.schema, "model-workbench/cli-capabilities/v1");
    assert_eq!(
        inventory.revision.as_deref(),
        option_env!("MODEL_WORKBENCH_REVISION")
    );
    for args in [
        &[FLAG, "--version"][..],
        &[FLAG, "review"],
        &["review", FLAG],
        &["--version", "skill", "show"],
    ] {
        let malformed = run(dir.path(), args);
        assert_eq!(malformed.status.code(), Some(2), "{args:?}: {malformed:?}");
        assert!(malformed.stdout.is_empty(), "{args:?}: {malformed:?}");
    }
    let root_help = run(dir.path(), &["--help"]);
    assert!(root_help.status.success(), "{root_help:?}");
    let root_help = String::from_utf8(root_help.stdout).unwrap();
    assert!(!root_help.contains(FLAG), "{root_help}");
    let command_names: BTreeSet<_> = root_help
        .split_once("Commands:\n")
        .unwrap()
        .1
        .split_once("\n\n")
        .unwrap()
        .0
        .lines()
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    let metadata_names = inventory
        .leaves
        .iter()
        .map(|leaf| leaf.path.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(command_names, metadata_names);

    for leaf in &inventory.leaves {
        let mut help: Vec<_> = leaf.path.split_whitespace().collect();
        help.push("--help");
        let result = run(dir.path(), &help);
        assert!(result.status.success(), "{help:?}: {result:?}");
        let rendered = String::from_utf8(result.stdout).unwrap();
        for option in &leaf.options {
            assert!(rendered.contains(option), "{help:?} did not show {option}");
        }
    }
    assert!(dir.path().read_dir().unwrap().next().is_none());

    // The matrix runner uses the tested executable's payload without rebuilding the CLI.
    println!("CLI_CAPABILITIES {}", output.trim_end());
}

#[test]
fn advertised_options_reach_execution_in_each_leaf() {
    let dir = tempfile::tempdir().unwrap();
    let (_, inventory) = read_inventory(dir.path());
    let missing = "missing-input";
    let proof_diagnostic = if cfg!(feature = "owned-structural-solver") {
        missing
    } else {
        "requires a CLI build with the owned-structural-solver feature"
    };
    let probes: &[Probe<'_>] = &[
        ("bundle", &[missing, "entry"], 2, missing),
        (
            "check",
            &[
                missing,
                "--scenario",
                "S",
                "--property",
                "P",
                "--work-limit",
                "1",
            ],
            2,
            missing,
        ),
        (
            "check-recording",
            &[
                missing,
                "--scenario",
                "S",
                "--mapping",
                missing,
                "--recording",
                missing,
            ],
            2,
            missing,
        ),
        (
            "compare",
            &[
                missing,
                "--scenario",
                "S",
                "--scenario",
                "T",
                "--property",
                "P",
                "--work-limit",
                "1",
            ],
            2,
            missing,
        ),
        ("compare-runs", &[missing, "missing-after"], 2, missing),
        (
            "contrast",
            &[
                missing,
                "--property",
                "P",
                "--baseline",
                "S",
                "--alternative",
                "T",
                "--mode",
                "behavior",
            ],
            2,
            missing,
        ),
        (
            "enumerate",
            &[
                missing,
                "--scenario",
                "S",
                "--property",
                "P",
                "--limit",
                "1",
            ],
            2,
            missing,
        ),
        (
            "fairness",
            &[
                missing,
                "--scenario",
                "S",
                "--property",
                "P",
                "--work-limit",
                "1",
            ],
            2,
            missing,
        ),
        (
            "inspect-property",
            &[missing, "--scenario", "S", "--property", "P", "--influence"],
            2,
            missing,
        ),
        (
            "quality",
            &[missing, "missing-manifest", "--work-limit", "1"],
            2,
            missing,
        ),
        (
            "refine",
            &[
                missing,
                "missing-abstract",
                "missing-mapping",
                "--scenario",
                "S",
                "--property",
                "P",
                "--abstract-scenario",
                "T",
                "--abstract-property",
                "Q",
            ],
            2,
            missing,
        ),
        (
            "replay",
            &[missing, "missing-trace", "--explain-guards", "1"],
            2,
            missing,
        ),
        (
            "replay-proof",
            &[
                missing,
                "missing-proof",
                "--scenario",
                "S",
                "--property",
                "P",
                "--phase",
                "target",
            ],
            2,
            proof_diagnostic,
        ),
        (
            "replay-refinement",
            &[
                missing,
                "missing-abstract",
                "missing-evidence",
                "--work-limit",
                "1",
            ],
            2,
            missing,
        ),
        (
            "review draft",
            &[missing, "missing-inventory", "--work-limit", "1"],
            2,
            "missing-inventory",
        ),
        (
            "review inventory",
            &[missing, "--work-limit", "1"],
            2,
            missing,
        ),
        (
            "review verify",
            &[
                missing,
                "missing-inventory",
                "missing-review",
                "--json",
                "--work-limit",
                "1",
            ],
            2,
            "missing-inventory",
        ),
        (
            "sensitivity",
            &[
                missing,
                "--scenario",
                "S",
                "--property",
                "P",
                "--rules",
                "Rule",
            ],
            2,
            missing,
        ),
        ("skill show", &[], 0, "model-checking"),
        ("skill write", &[missing, "--check"], 1, "missing "),
    ];

    let probed: BTreeSet<_> = probes.iter().map(|(path, _, _, _)| *path).collect();
    let advertised: BTreeSet<_> = inventory
        .leaves
        .iter()
        .map(|leaf| leaf.path.as_str())
        .collect();
    assert_eq!(probed, advertised);
    assert_eq!(probed.len(), probes.len());

    for &(path, arguments, status, diagnostic) in probes {
        let leaf = inventory
            .leaves
            .iter()
            .find(|leaf| leaf.path == path)
            .unwrap();
        for &flag in arguments
            .iter()
            .filter(|argument| argument.starts_with("--"))
        {
            assert!(leaf.options.contains(flag), "{path} omits {flag}");
        }
        let command: Vec<_> = path
            .split_whitespace()
            .chain(arguments.iter().copied())
            .collect();
        let result = run(dir.path(), &command);
        assert_eq!(
            result.status.code(),
            Some(status),
            "{command:?}: {result:?}"
        );
        let text = if status == 2 {
            &result.stderr
        } else {
            &result.stdout
        };
        assert!(
            String::from_utf8_lossy(text).contains(diagnostic),
            "{command:?}: {result:?}"
        );
    }
    for (action, extra) in [
        ("draft", &["missing-inventory"][..]),
        ("inventory", &[][..]),
    ] {
        let mut command = vec!["review", action, missing];
        command.extend(extra);
        command.push("--json");
        let result = run(dir.path(), &command);
        assert_eq!(result.status.code(), Some(2), "{command:?}: {result:?}");
        assert!(result.stdout.is_empty(), "{command:?}: {result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("unexpected argument '--json'"),
            "{command:?}: {result:?}"
        );
    }
    assert!(dir.path().read_dir().unwrap().next().is_none());
}
