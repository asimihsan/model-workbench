use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn digest(bytes: &[u8]) -> String {
    lower_hex(&Sha256::digest(bytes))
}

/// Lowercase hexadecimal for digest bytes; `sha2` 0.11 outputs no longer implement `LowerHex`.
pub fn lower_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

pub fn root() -> PathBuf {
    source_root(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}
fn source_root(compiled: PathBuf) -> PathBuf {
    // Keep missing build paths: the caller's current directory may be unrelated.
    compiled.canonicalize().unwrap_or(compiled)
}
fn command(root: &Path, args: &[&str]) -> Option<String> {
    let result = Command::new(args[0])
        .args(&args[1..])
        .current_dir(root)
        .output()
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}
pub fn capture() -> Result<Value, String> {
    capture_at_root(&root())
}
fn capture_at_root(root: &Path) -> Result<Value, String> {
    let binary = std::env::current_exe().map_err(|e| e.to_string())?;
    let listed = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(root)
        .output()
        .ok()
        .filter(|result| result.status.success());
    let capture_digest = if let Some(listed) = listed {
        let mut paths: Vec<_> = listed
            .stdout
            .split(|&byte| byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8(path.to_vec()).map_err(|error| error.to_string()))
            .collect::<Result<_, _>>()?;
        paths.sort();
        paths.dedup();
        let mut source = Sha256::new();
        for path in paths {
            if path.starts_with(".codex/") || path.starts_with(".idea/") {
                continue;
            }
            let file = root.join(&path);
            source.update(path.as_bytes());
            source.update([0]);
            if file.is_symlink() {
                source.update(
                    fs::read_link(file)
                        .map_err(|error| error.to_string())?
                        .as_os_str()
                        .as_encoded_bytes(),
                );
            } else if file.is_file() {
                source.update(fs::read(file).map_err(|error| error.to_string())?);
            }
            source.update([0]);
        }
        Some(lower_hex(&source.finalize()))
    } else {
        None
    };
    let dirty = command(root, &["git", "status", "--porcelain"]).map(|status| !status.is_empty());
    Ok(
        json!({"revision":command(root, &["git","rev-parse","HEAD"]),"dirty":dirty,
        "capture_source_tree_sha256":capture_digest,
        "build_source_sha256":env!("WORKBENCH_BUILD_SOURCE_SHA256"),
        "build_source_protocol":"workbench-product-source-v1",
        "build_revision":env!("WORKBENCH_BUILD_REVISION"),
        "build_target":env!("WORKBENCH_BUILD_TARGET"),
        "build_features":env!("WORKBENCH_BUILD_FEATURES"),
        "build_rustc":env!("WORKBENCH_BUILD_RUSTC"),
        "build_rustflags":env!("WORKBENCH_BUILD_RUSTFLAGS"),
        "build_profile":env!("WORKBENCH_BUILD_PROFILE"),"private_configuration_excluded":true,
        "binary":binary,"binary_sha256":digest(&fs::read(&binary).map_err(|e|e.to_string())?),
        "rustc":command(root, &["rustc","--version"]),"cargo":command(root, &["cargo","--version"]),
        "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "phase_events":cfg!(feature="phase-events"),"allocator":crate::heap::allocator()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_keeps_the_lowercase_sha256_identity_format() {
        // FIPS 180-2 vectors pin the persisted format across sha2 releases.
        assert_eq!(
            digest(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(
            env!("WORKBENCH_BUILD_SOURCE_SHA256")
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                && env!("WORKBENCH_BUILD_SOURCE_SHA256").len() == 64
        );
    }

    #[test]
    fn missing_source_root_retains_embedded_identity_without_claiming_current_tree() {
        // A child of the executable file cannot exist as a directory. This
        // injects an unavailable source root without changing files or cwd.
        let absent = std::env::current_exe().unwrap().join("absent-source-root");
        assert_eq!(source_root(absent.clone()), absent);
        let identity = capture_at_root(&absent).unwrap();
        assert_eq!(
            identity["build_source_sha256"],
            env!("WORKBENCH_BUILD_SOURCE_SHA256")
        );
        assert_eq!(identity["build_revision"], env!("WORKBENCH_BUILD_REVISION"));
        assert_eq!(identity["build_rustc"], env!("WORKBENCH_BUILD_RUSTC"));
        for field in [
            "capture_source_tree_sha256",
            "revision",
            "dirty",
            "rustc",
            "cargo",
        ] {
            assert!(identity[field].is_null(), "unexpected available {field}");
        }
        assert_eq!(identity["binary_sha256"].as_str().unwrap().len(), 64);
    }
}
