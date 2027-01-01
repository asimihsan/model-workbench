use std::{fs, path::Path, process::Command};

const CLI: &str = env!("CARGO_BIN_EXE_model-workbench");
#[path = "help_examples/cases.rs"]
mod cases;
use cases::{CHECK, COVERED, FIXTURES, LOCK, PENDING, REPLAY, TRACE};

struct Example {
    args: &'static [&'static str],
    status: i32,
    marker: &'static str,
    creates: Option<&'static str>,
}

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
        let args: Vec<_> = argv.collect();
        if let [.., operator, name] = args.as_slice()
            && operator == ">"
            && !line.trim_end().ends_with(&format!(" > {name}"))
        {
            return Err("expected an unquoted terminal redirection");
        }
        cases.push(args);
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
    let (args, redirected) = match args {
        [command @ .., redirection, name] if redirection == ">" => {
            if case.creates != Some(name.as_str()) {
                return Err(format!("unexpected example output path: {name}"));
            }
            (command, Some(name))
        }
        _ => (args, None),
    };
    let output = Command::new(CLI)
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.code() != Some(case.status) || !stdout.contains(case.marker) {
        return Err(format!("{args:?}: {output:?}"));
    }
    if let Some(path) = redirected {
        fs::write(dir.join(path), &output.stdout).map_err(|error| error.to_string())?;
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
    for &fixture in FIXTURES {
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
        if leaf == "review verify" {
            let draft = fs::read_to_string(dir.path().join("draft.md")).unwrap();
            assert!(draft.contains("<!-- workbench-pending: 1 -->"));
            let review = draft
                .replace(
                    "TODO: Explain the finding or give a reason for omitting this check.",
                    "The inventory confirms mutual exclusion in the Weak scenario.",
                )
                .replace(
                    "<!-- workbench-pending: 1 -->",
                    "<!-- workbench-cite: 1 -->",
                );
            fs::write(dir.path().join("review.md"), review).unwrap();
        }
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
                let commands = scoped.split_once("Commands:\n").unwrap().1;
                for line in commands.split("\n\n").next().unwrap().lines() {
                    let action = line.split_whitespace().next().unwrap();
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
    for operator in ["'>'", "\\>"] {
        let example = format!(
            "Examples:\n  model-workbench review inventory model {operator} inventory.json"
        );
        assert_eq!(
            extract(&example),
            Err("expected an unquoted terminal redirection")
        );
    }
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
