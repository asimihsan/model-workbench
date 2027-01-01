use std::{fs, path::Path, process::Command};

const CLI: &str = env!("CARGO_BIN_EXE_model-workbench");
const LOCK: &str = "examples/fair-lock/fair_lock.model";
const ROLLBACK: &str = "examples/rollback/rollback.model";
const STARTUP: &str = "examples/startup/startup.model";
const PRINT_SHOP: &str = "examples/print-shop/print_shop.model";
const QUALITY_MANIFEST: &str = "examples/print-shop/quality.json";
const BUNDLE_MANIFEST: &str = "examples/rollback/releases.bundle.json";
const DEVICE_LOG: &str = "crates/workbench/tests/fixtures/device_log.model";
const SHORT_LOG: &str = "crates/workbench/tests/fixtures/log_in_short.model";
const REFINEMENT_MAPPING: &str = "crates/workbench/tests/fixtures/log_refinement.json";
const REFINEMENT_EVIDENCE: &str = "safety.refinement.json";
const PUBLISHING: &str = "examples/structural-proof/publishing.model";
#[cfg(feature = "owned-structural-solver")]
const PROOF: &str = "proof.json";
const ORDERED_NOTICES: &str = "examples/ordered-notices/ordered_notices.model";
const TRACE: &str = "waiting trace.json";

struct Example {
    args: &'static [&'static str],
    status: i32,
    marker: &'static str,
    creates: Option<&'static str>,
}

const CHECK: &[Example] = &[
    Example {
        args: &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--trace",
            TRACE,
        ],
        status: 0,
        marker: "verdict=found",
        creates: Some(TRACE),
    },
    Example {
        args: &[
            "check",
            ROLLBACK,
            "--scenario",
            "reorderable",
            "--property",
            "ConvergedWhenQuiescent",
        ],
        status: 1,
        marker: "verdict=violation",
        creates: None,
    },
    Example {
        args: &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--work-limit",
            "0",
        ],
        status: 3,
        marker: "verdict=cutoff",
        creates: None,
    },
];
const REPLAY: &[Example] = &[Example {
    args: &["replay", LOCK, TRACE],
    status: 0,
    marker: "verdict=valid-replay",
    creates: None,
}];
const COMPARE: &[Example] = &[Example {
    args: &[
        "compare",
        LOCK,
        "--property",
        "MutualExclusion",
        "--scenario",
        "Weak",
        "--scenario",
        "Strong",
    ],
    status: 0,
    marker: "scenario=\"Strong\"",
    creates: None,
}];

const BUNDLE: &[Example] = &[Example {
    args: &["bundle", BUNDLE_MANIFEST, "deployment"],
    status: 0,
    marker: "// model-workbench bundle v1 ",
    creates: None,
}];

const COMPARE_RUNS: &[Example] = &[Example {
    args: &["compare-runs", "before.json", "after.json"],
    status: 0,
    marker: "comparison=completed_after_cutoff before=cutoff after=holds",
    creates: None,
}];

const QUALITY: &[Example] = &[Example {
    args: &["quality", PRINT_SHOP, QUALITY_MANIFEST],
    status: 0,
    marker: "\"schema\":\"model-workbench/quality/v1\"",
    creates: None,
}];

const ENUMERATE: &[Example] = &[Example {
    args: &[
        "enumerate",
        STARTUP,
        "--scenario",
        "Fair",
        "--property",
        "HasDependency",
        "--limit",
        "1",
    ],
    status: 0,
    marker: "\"status\":\"more\"",
    creates: None,
}];

const INSPECT: &[Example] = &[Example {
    args: &[
        "inspect-property",
        LOCK,
        "--scenario",
        "Strong",
        "--property",
        "NoStarvation",
    ],
    status: 0,
    marker: "NoStarvation in Strong",
    creates: None,
}];

const REFINE: &[Example] = &[Example {
    args: &[
        "refine",
        DEVICE_LOG,
        SHORT_LOG,
        REFINEMENT_MAPPING,
        "--scenario",
        "PositionFirst",
        "--property",
        "NothingSkipped",
        "--abstract-scenario",
        "Fair",
        "--abstract-property",
        "NeverAhead",
        "--work-limit",
        "100000000",
        "--json",
        "--evidence-dir",
        ".",
    ],
    status: 1,
    marker: "\"schema\":\"model-workbench/refinement/v1\"",
    creates: Some(REFINEMENT_EVIDENCE),
}];

const REPLAY_REFINEMENT: &[Example] = &[Example {
    args: &[
        "replay-refinement",
        DEVICE_LOG,
        SHORT_LOG,
        REFINEMENT_EVIDENCE,
    ],
    status: 0,
    marker: "Verified Safety failure after 5 steps",
    creates: None,
}];

#[cfg(feature = "owned-structural-solver")]
const REPLAY_PROOF: &[Example] = &[
    Example {
        args: &[
            "check",
            PUBLISHING,
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--solver",
            "owned",
            "--proof-out",
            PROOF,
            "--json",
        ],
        status: 0,
        marker: "\"verdict\":\"holds\"",
        creates: Some(PROOF),
    },
    Example {
        args: &[
            "replay-proof",
            PUBLISHING,
            PROOF,
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--phase",
            "target",
        ],
        status: 0,
        marker: "verified Boolean contradiction for \"target\" phase",
        creates: None,
    },
];

const FAIRNESS: &[Example] = &[Example {
    args: &[
        "fairness",
        LOCK,
        "--property",
        "NoStarvation",
        "--scenario",
        "Weak",
        "--scenario",
        "Strong",
        "--reuse-graph",
    ],
    status: 0,
    marker: "scenario=Strong verdict=holds",
    creates: None,
}];

const CONTRAST: &[Example] = &[Example {
    args: &[
        "contrast",
        LOCK,
        "--property",
        "NoStarvation",
        "--baseline",
        "Weak",
        "--alternative",
        "Strong",
    ],
    status: 0,
    marker: "assessment=excluded",
    creates: None,
}];

const SENSITIVITY: &[Example] = &[Example {
    args: &[
        "sensitivity",
        ORDERED_NOTICES,
        "--scenario",
        "TwoCarriers",
        "--rules",
        "rejectStale,secondCarrier",
        "--pairs",
        "--property",
        "NeverShowOlder",
        "--property",
        "FinalNoticeIsLatest",
        "--json",
    ],
    status: 1,
    marker: "\"schema\":\"model-workbench/rule-sensitivity/v4\"",
    creates: None,
}];

const COVERED: &[(&str, &[Example])] = &[
    ("check", CHECK),
    ("replay", REPLAY),
    ("compare", COMPARE),
    ("bundle", BUNDLE),
    ("compare-runs", COMPARE_RUNS),
    ("quality", QUALITY),
    ("enumerate", ENUMERATE),
    ("inspect-property", INSPECT),
    ("refine", REFINE),
    ("fairness", FAIRNESS),
    ("contrast", CONTRAST),
    ("sensitivity", SENSITIVITY),
    ("replay-refinement", REPLAY_REFINEMENT),
    #[cfg(feature = "owned-structural-solver")]
    ("replay-proof", REPLAY_PROOF),
];
const PENDING: &[&str] = &[
    "check-recording",
    #[cfg(not(feature = "owned-structural-solver"))]
    "replay-proof",
    "review draft",
    "review inventory",
    "review verify",
    "skill show",
    "skill write",
];

fn help(path: &str) -> String {
    let output = Command::new(CLI)
        .env("COLUMNS", "60")
        .args(path.split_whitespace())
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success(), "{path}: {output:?}");
    assert!(output.stderr.is_empty(), "{path}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Parse one indented shell-quoted invocation per line. A backslash before a
/// newline continues the same invocation. The recovered argv runs without a shell.
fn extract(help: &str) -> Result<Vec<Vec<String>>, &'static str> {
    let (_, block) = help.split_once("Examples:\n").ok_or("missing examples")?;
    let block = block.replace("\\\n", "");
    let mut cases = Vec::new();
    for line in block.lines().filter(|line| !line.trim().is_empty()) {
        let mut argv = shlex::split(line).ok_or("invalid quoting")?.into_iter();
        if argv.next().as_deref() != Some("model-workbench") {
            return Err("invalid executable");
        }
        cases.push(argv.collect());
    }
    if cases.is_empty() {
        return Err("missing examples");
    }
    Ok(cases)
}

fn verify(help: &str, cases: &[Example]) -> Result<Vec<Vec<String>>, &'static str> {
    let commands = extract(help)?;
    if commands.len() != cases.len() || commands.iter().zip(cases).any(|(a, b)| a != b.args) {
        return Err("unexpected example arguments");
    }
    Ok(commands)
}

fn run(dir: &Path, args: &[String], case: &Example) -> Result<(), String> {
    if let Some(path) = case.creates
        && dir.join(path).exists()
    {
        return Err(format!("artifact already exists: {path}"));
    }
    let output = Command::new(CLI)
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.code() != Some(case.status) || !stdout.contains(case.marker) {
        return Err(format!("{args:?}: {output:?}"));
    }
    if let Some(path) = case.creates
        && !fs::metadata(dir.join(path)).is_ok_and(|metadata| metadata.len() > 0)
    {
        return Err(format!("example did not create {path}"));
    }
    Ok(())
}

#[test]
fn covered_examples_run_as_printed() {
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for fixture in [
        LOCK,
        ROLLBACK,
        BUNDLE_MANIFEST,
        PRINT_SHOP,
        QUALITY_MANIFEST,
        STARTUP,
        DEVICE_LOG,
        SHORT_LOG,
        REFINEMENT_MAPPING,
        PUBLISHING,
        ORDERED_NOTICES,
    ] {
        let destination = dir.path().join(fixture);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(root.join(fixture), destination).unwrap();
    }
    for (file, extra, status) in [
        ("before.json", &["--work-limit", "0"][..], 3),
        ("after.json", &[][..], 0),
    ] {
        let report = Command::new(CLI)
            .current_dir(dir.path())
            .args([
                "check",
                LOCK,
                "--scenario",
                "Strong",
                "--property",
                "NoStarvation",
                "--json",
            ])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(report.status.code(), Some(status), "{report:?}");
        fs::write(dir.path().join(file), report.stdout).unwrap();
    }
    for &(leaf, cases) in COVERED {
        let text = help(leaf);
        let block = text.split_once("Examples:\n").unwrap().1;
        assert!(block.lines().all(|line| line.len() <= 72), "{block}");
        let commands = verify(&text, cases).unwrap_or_else(|error| panic!("{leaf}: {error}"));
        for (args, case) in commands.iter().zip(cases) {
            run(dir.path(), args, case).unwrap();
        }
    }
    let replay = verify(&help("replay"), REPLAY).unwrap();
    fs::remove_file(dir.path().join(TRACE)).unwrap();
    let missing = Command::new(CLI)
        .current_dir(dir.path())
        .args(&replay[0])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2), "{missing:?}");
    assert!(missing.stdout.is_empty(), "{missing:?}");
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains(TRACE),
        "{missing:?}"
    );
}

#[test]
fn root_inventory_has_explicit_example_owners() {
    use std::collections::BTreeSet;
    let root = help("");
    assert!(!root.contains("Examples:"), "{root}");
    let commands = root
        .split_once("Commands:\n")
        .unwrap()
        .1
        .split("\n\n")
        .next()
        .unwrap();
    let mut leaves = BTreeSet::new();
    for line in commands.lines() {
        match line.split_whitespace().next().unwrap() {
            family @ ("review" | "skill") => {
                let scoped = help(family);
                for action in scoped.lines().filter_map(|line| {
                    let rest = line.strip_prefix("model-workbench ")?;
                    let (command, rest) = rest.split_once(' ')?;
                    (command == family).then(|| rest.split_whitespace().next().unwrap())
                }) {
                    assert!(leaves.insert(format!("{family} {action}")));
                }
            }
            command => assert!(leaves.insert(command.to_owned())),
        }
    }
    let expected = COVERED
        .iter()
        .map(|(name, _)| *name)
        .chain(PENDING.iter().copied())
        .map(str::to_owned)
        .collect();
    assert_eq!(leaves, expected);
    for pending in PENDING {
        assert!(
            !help(pending).contains("Examples:"),
            "enroll {pending} in the example checks"
        );
    }
}

#[test]
fn rejects_missing_stale_or_malformed_examples() {
    assert_eq!(
        verify(
            &format!("{}\n\n  model-workbench replay --stale", help("replay")),
            REPLAY
        ),
        Err("unexpected example arguments")
    );
    assert_eq!(extract("Examples:\n"), Err("missing examples"));
    assert_eq!(verify("Usage only", REPLAY), Err("missing examples"));
    assert_eq!(
        extract("Examples:\n  model-workbench check \"bad"),
        Err("invalid quoting")
    );
    assert_eq!(
        verify(
            &help("check").replace("--work-limit", "--stale-limit"),
            CHECK
        ),
        Err("unexpected example arguments")
    );
    assert_eq!(
        extract("Examples:\n  model-workbench replay \\\n    \"a path\"").unwrap(),
        vec![vec!["replay", "a path"]]
    );
}
