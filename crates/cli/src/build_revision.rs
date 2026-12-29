use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub struct Stamp {
    pub revision: Option<String>,
    pub watch: Vec<PathBuf>,
}

/// Use the supplied checkout even when invoked inside another repository's hook.
pub fn git_command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("--no-optional-locks").arg("-C").arg(root);
    for name in [
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_OBJECT_DIRECTORY",
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_GRAFT_FILE",
        "GIT_INDEX_FILE",
        "GIT_NO_REPLACE_OBJECTS",
        "GIT_REPLACE_REF_BASE",
        "GIT_PREFIX",
        "GIT_SHALLOW_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(name);
    }
    command
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = git_command(root).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

pub fn resolve(root: &Path, explicit: Option<String>) -> Stamp {
    let unknown = Stamp {
        revision: None,
        watch: vec![],
    };
    if let Some(value) = explicit {
        assert!(
            !value.is_empty() && !value.contains(['\n', '\r']),
            "MODEL_WORKBENCH_REVISION must be a nonempty single line"
        );
        return Stamp {
            revision: Some(value),
            watch: vec![],
        };
    }

    if !root.join(".git").exists() {
        return unknown;
    }
    let Some(hash) = git(root, &["rev-parse", "--verify", "HEAD"]) else {
        return unknown;
    };
    let hash = hash.trim();
    if !matches!(hash.len(), 40 | 64) || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return unknown;
    }
    let Some(changes) = git(root, &["status", "--porcelain", "--untracked-files=no"]) else {
        return unknown;
    };
    let Some(tracked) = git(root, &["ls-files", "-z"]) else {
        return unknown;
    };

    // Register tracked source changes and the Git metadata that can move HEAD
    // without modifying those files. --git-path also resolves linked worktrees.
    let marker = root.join(".git");
    let mut watch = Vec::new();
    if marker.is_file() {
        watch.push(marker);
    }
    let metadata = |key: &str| {
        git(
            root,
            &["rev-parse", "--path-format=absolute", "--git-path", key],
        )
        .map(|path| PathBuf::from(path.trim()))
    };
    for key in ["HEAD", "index", "packed-refs"] {
        watch.extend(metadata(key).filter(|path| path.exists()));
    }
    if let Some(reference) = git(root, &["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = metadata(reference.trim())
    {
        // A packed ref can later gain a loose representation. Track the
        // closest existing ref directory so creation of that file is noticed.
        watch.extend(
            path.ancestors()
                .find(|path| path.exists())
                .map(Path::to_owned),
        );
    }
    watch.extend(tracked.split_terminator('\0').map(|file| root.join(file)));
    let suffix = if changes.is_empty() { "" } else { "-dirty" };
    Stamp {
        revision: Some(format!("{hash}{suffix}")),
        watch,
    }
}
