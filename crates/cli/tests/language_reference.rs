use std::{path::Path, process::Command};

const GUIDE: &str = include_str!("../../../site/docs/model-language.md");

fn example(name: &str) -> &str {
    let header = format!("model {name} {{");
    GUIDE
        .split("```text\n")
        .skip(1)
        .filter_map(|block| block.split_once("\n```").map(|(source, _)| source))
        .find(|source| source.starts_with(header.as_str()))
        .unwrap_or_else(|| panic!("missing {name} fenced model"))
}

fn run(directory: &Path, args: &[&str]) {
    let logical_lines = GUIDE.replace("\\\n", "");
    let command = format!("model-workbench {}", args.join(" "));
    assert!(
        logical_lines.lines().any(|line| line
            .trim_matches('`')
            .trim_end_matches("`.")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            == command),
        "missing documented command: {command}"
    );
    let result = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "{args:?}: {result:?}");
}

#[test]
fn documented_checks_and_strict_replay_run_as_written() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    std::fs::write(path.join("access-index.model"), example("AccessIndex")).unwrap();
    std::fs::write(
        path.join("notice-delivery.model"),
        example("NoticeDelivery"),
    )
    .unwrap();

    run(path, &["check", "access-index.model", "--all"]);
    run(path, &["check", "notice-delivery.model", "--all"]);
    run(
        path,
        &[
            "check",
            "notice-delivery.model",
            "--scenario",
            "Reversed",
            "--property",
            "NeverShowOlder",
            "--trace",
            "reversed.json",
        ],
    );
    assert!(path.join("reversed.json").is_file());
    run(path, &["replay", "notice-delivery.model", "reversed.json"]);
}
