#[path = "../src/build_revision.rs"]
mod revision;

use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = revision::git_command(root)
        .args([
            "-c",
            "user.name=Workbench Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[test]
fn revision_tracks_explicit_clean_dirty_and_rebuilt_sources() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let unknown = revision::resolve(root, None);
    assert!(unknown.revision.is_none() && unknown.watch.is_empty());
    let explicit = revision::resolve(root, Some("explicit-build".into()));
    assert_eq!(explicit.revision.as_deref(), Some("explicit-build"));
    assert!(explicit.watch.is_empty());
    // Git is optional in source distributions and some compile workers.
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    git(root, &["init", "-q", "-b", "main"]);
    let source = root.join("controlled");
    fs::write(&source, "original").unwrap();
    git(root, &["add", "controlled"]);
    git(root, &["commit", "-qm", "initial"]);
    let first = git(root, &["rev-parse", "HEAD"]);
    let clean = revision::resolve(root, None);
    assert_eq!(clean.revision.as_deref(), Some(first.as_str()));
    assert!(clean.watch.contains(&source));
    assert!(clean.watch.contains(&root.join(".git/HEAD")));
    assert!(clean.watch.contains(&root.join(".git/refs/heads/main")));
    assert!(!clean.watch.contains(&root.join(".git")));
    for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        assert!(
            revision::git_command(root)
                .get_envs()
                .any(|(name, value)| name == key && value.is_none())
        );
    }
    git(root, &["pack-refs", "--all"]);
    let packed = revision::resolve(root, None);
    assert_eq!(packed.revision, clean.revision);
    assert!(packed.watch.contains(&root.join(".git/packed-refs")));
    assert!(
        packed
            .watch
            .iter()
            .any(|path| path.ends_with("refs/heads") || path.ends_with("refs"))
    );
    fs::write(&source, "edited").unwrap();
    assert_eq!(
        revision::resolve(root, None).revision,
        Some(format!("{first}-dirty"))
    );
    assert_eq!(
        revision::resolve(root, Some("supplied".into()))
            .revision
            .as_deref(),
        Some("supplied")
    );
    git(root, &["commit", "-qam", "edit"]);
    let second = git(root, &["rev-parse", "HEAD"]);
    assert_ne!(second, first);
    assert_eq!(revision::resolve(root, None).revision, Some(second));
    let sibling = tempfile::tempdir().unwrap();
    git(
        root,
        &[
            "worktree",
            "add",
            "--detach",
            sibling.path().to_str().unwrap(),
            &first,
        ],
    );
    let detached = revision::resolve(sibling.path(), None);
    assert_eq!(detached.revision, Some(first));
    assert!(detached.watch.iter().any(|path| path.ends_with("HEAD")));
}
