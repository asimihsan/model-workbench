use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use model_workbench_protocol::skill::Manifest;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
}

fn write(path: &Path, more: &[&str], code: i32) -> Output {
    let output = cli()
        .args(["skill", "write"])
        .arg(path)
        .args(more)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    output
}

fn text(output: Output) -> String {
    String::from_utf8(output.stdout).unwrap()
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn checked_export_matches_every_tracked_skill_file_and_the_build() {
    let source = Path::new(super::ROOT).join("skills/model-checking");
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().canonicalize().unwrap().join("model-checking");
    let missing = text(write(&destination, &["--check"], 1));
    assert!(missing.contains("missing"));
    assert!(!destination.exists());

    let shown = cli().args(["skill", "show"]).output().unwrap();
    assert!(shown.status.success(), "{shown:?}");
    assert_eq!(shown.stdout, fs::read(source.join("SKILL.md")).unwrap());

    let installed = text(write(&destination, &[], 0));
    let receipt = fs::read(destination.join("manifest.json")).unwrap();
    let manifest: Manifest<'_> = serde_json::from_slice(&receipt).unwrap();
    assert_eq!(manifest.name, "model-checking");
    let schema = schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Manifest<'static>>();
    let parsed: Value = serde_json::from_slice(&receipt).unwrap();
    let validator = jsonschema::draft202012::new(schema.as_value()).unwrap();
    validator.validate(&parsed).unwrap();
    assert_eq!(manifest.engine.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(
        manifest.engine.revision.as_deref(),
        option_env!("MODEL_WORKBENCH_REVISION")
    );
    let [main, ..] = manifest.files.as_slice() else {
        panic!("manifest is empty");
    };
    assert_eq!(main.path, "SKILL.md");
    let documents = super::documents();
    assert_eq!(manifest.files.len(), documents.len());
    for (member, document) in manifest.files.iter().zip(documents) {
        let relative = document.strip_prefix(&source).unwrap();
        assert_eq!(Path::new(&member.path), relative);
        let expected = fs::read(&document).unwrap();
        assert_eq!(member.sha256, digest(&expected));
        assert_eq!(fs::read(destination.join(relative)).unwrap(), expected);
        assert!(installed.contains(&format!("wrote {}", destination.join(relative).display())));
    }
    assert!(
        text(write(&destination, &["--check"], 0))
            .lines()
            .all(|line| line.starts_with("current "))
    );
    assert!(
        text(write(&destination, &[], 0))
            .lines()
            .all(|line| line.starts_with("current "))
    );
    assert_eq!(
        fs::read(destination.join("manifest.json")).unwrap(),
        receipt
    );
}

#[test]
fn incomplete_install_and_conflicts_are_visible_before_writing() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().canonicalize().unwrap().join("skill");
    write(&destination, &[], 0);
    let changed = destination.join("references/review.md");
    let absent = destination.join("references/verification.md");
    let extra = destination.join("local-notes.md");
    fs::write(&changed, b"my edits").unwrap();
    fs::remove_file(&absent).unwrap();
    fs::write(&extra, b"my notes").unwrap();
    let check = text(write(&destination, &["--check"], 1));
    assert!(check.contains(&format!("changed {}", changed.display())));
    assert!(check.contains(&format!("missing {}", absent.display())));
    let refused = write(&destination, &[], 2);
    assert!(String::from_utf8_lossy(&refused.stderr).contains(changed.to_str().unwrap()));
    assert!(!absent.exists());
    assert_eq!(fs::read(&changed).unwrap(), b"my edits");
    write(&destination, &["--force"], 0);
    write(&destination, &["--check"], 0);
    assert!(absent.is_file());
    assert_eq!(fs::read(&extra).unwrap(), b"my notes");
}

#[test]
fn stale_manifest_does_not_supply_paths_for_export() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().canonicalize().unwrap().join("skill");
    write(&destination, &[], 0);
    let external = root.path().join("keep");
    fs::write(&external, b"keep").unwrap();
    let path = destination.join("manifest.json");
    let canonical = fs::read(&path).unwrap();
    let mut old: Value = serde_json::from_slice(&canonical).unwrap();
    old["engine"]["version"] = json!("9.0.0");
    old["files"][0]["path"] = json!("../keep");
    let old = serde_json::to_vec(&old).unwrap();
    fs::write(&path, &old).unwrap();
    let output = text(write(&destination, &["--check"], 1));
    assert!(output.contains("stale build"));
    assert_eq!(fs::read(&path).unwrap(), old);
    write(&destination, &[], 2);
    write(&destination, &["--force"], 0);
    assert_eq!(fs::read(&path).unwrap(), canonical);
    assert_eq!(fs::read(external).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn refuses_linked_paths_and_replaces_hardlinks_without_mutating_their_target() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let backup = outside.join("keep");
    fs::write(&backup, b"keep").unwrap();
    let destination = root.path().canonicalize().unwrap().join("skill");
    symlink(&outside, &destination).unwrap();
    write(&destination, &["--force"], 2);
    write(&destination, &["--check"], 2);
    write(&destination.join("."), &["--force"], 2);
    write(&destination.join("nested-skill"), &[], 2);
    assert!(!outside.join("nested-skill").exists());
    fs::remove_file(&destination).unwrap();

    fs::create_dir(&destination).unwrap();
    let references = destination.join("references");
    symlink(&outside, &references).unwrap();
    write(&destination, &["--force"], 2);
    assert!(!destination.join("SKILL.md").exists());
    fs::remove_file(&references).unwrap();

    write(&destination, &[], 0);
    let leaf = references.join("review.md");
    fs::remove_file(&leaf).unwrap();
    symlink(&backup, &leaf).unwrap();
    write(&destination, &["--force"], 2);
    fs::remove_file(&leaf).unwrap();
    symlink(outside.join("absent"), &leaf).unwrap();
    write(&destination, &["--force"], 2);
    fs::remove_file(&leaf).unwrap();

    fs::hard_link(&backup, &leaf).unwrap();
    write(&destination, &["--force"], 0);
    assert_eq!(fs::read(&backup).unwrap(), b"keep");
    assert_eq!(outside.read_dir().unwrap().count(), 1);
    write(&destination, &["--check"], 0);
}

#[test]
fn malformed_requests_do_not_change_the_destination() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap().join("skill");
    write(&path, &["--force", "--check"], 2);
    for invalid in ["", "--check", "--force", "unused/../skill"] {
        let output = cli()
            .args(["skill", "write", invalid])
            .current_dir(root.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
    }
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
    let help = cli().args(["skill", "--help"]).output().unwrap();
    assert!(help.status.success(), "{help:?}");
    let family = text(help);
    let commands = family.split_once("Commands:\n").unwrap().1;
    for action in ["show", "write"] {
        assert!(
            commands
                .lines()
                .any(|line| line.split_whitespace().next() == Some(action)),
            "{family}"
        );
    }
    let usage = cli().args(["skill", "write", "--help"]).output().unwrap();
    assert!(usage.status.success(), "{usage:?}");
    assert!(text(usage).contains("Usage: model-workbench skill write [OPTIONS] <DIR>"));
}
