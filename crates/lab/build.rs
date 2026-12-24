//! Bind a diagnostic binary to product sources at compile time, not capture time.
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

fn collect(root: &Path, dir: &Path, paths: &mut Vec<PathBuf>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries: Vec<_> = fs::read_dir(dir)
        .expect("read product source directory")
        .map(|entry| entry.expect("read entry").path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if matches!(
            name,
            "target" | "dist" | "node_modules" | ".git" | ".jj" | ".cache"
        ) {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).expect("source metadata");
        if metadata.file_type().is_symlink() {
            // Source symlinks can escape the tree and defeat dependency watching.
            panic!(
                "source identity requires ordinary product files: {}",
                path.strip_prefix(root).unwrap().display()
            );
        }
        if metadata.is_dir() {
            collect(root, &path, paths);
        } else if name == "Cargo.toml"
            || matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("rs" | "model" | "grammar")
            )
        {
            paths.push(path);
        }
    }
}
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let result = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let mut paths = vec![
        root.join("Cargo.toml"),
        root.join("Cargo.lock"),
        root.join("rust-toolchain.toml"),
    ];
    let mut crates: Vec<_> = fs::read_dir(root.join("crates"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    crates.sort();
    for package in crates {
        if !package.is_dir() {
            continue;
        }
        paths.push(package.join("Cargo.toml"));
        if package.join("build.rs").is_file() {
            paths.push(package.join("build.rs"));
        }
        if package.join("src").is_dir() {
            collect(&root, &package.join("src"), &mut paths);
        }
    }
    collect(&root, &root.join("examples"), &mut paths);
    paths.sort();
    paths.dedup();
    let mut digest = Sha256::new();
    digest.update(b"workbench-product-source-v1\0");
    for path in paths {
        println!("cargo:rerun-if-changed={}", path.display());
        digest.update(
            path.strip_prefix(&root)
                .unwrap()
                .as_os_str()
                .as_encoded_bytes(),
        );
        digest.update([0]);
        let mut file = fs::File::open(&path).expect("read product source");
        let mut buffer = [0u8; 65536];
        loop {
            let length = file.read(&mut buffer).expect("hash source");
            if length == 0 {
                break;
            }
            digest.update(&buffer[..length]);
        }
        digest.update([0]);
    }
    if let Some(head) = git(&root, &["rev-parse", "--git-path", "HEAD"]) {
        println!("cargo:rerun-if-changed={}", root.join(head).display());
    }
    if let Some(branch) = git(&root, &["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git(&root, &["rev-parse", "--git-path", &branch])
    {
        println!("cargo:rerun-if-changed={}", root.join(path).display());
    }
    println!("cargo:rerun-if-env-changed=WORKBENCH_SOURCE_REVISION");
    let revision = env::var("WORKBENCH_SOURCE_REVISION")
        .ok()
        .inspect(|revision| {
            assert!(
                matches!(revision.len(), 40 | 64)
                    && revision.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "WORKBENCH_SOURCE_REVISION must be a full frozen revision hash"
            );
        })
        .or_else(|| git(&root, &["rev-parse", "HEAD"]))
        .unwrap_or_else(|| "unavailable-source-export".into());
    let compiler = Command::new(env::var_os("RUSTC").expect("RUSTC"))
        .arg("--version")
        .output()
        .expect("build compiler identity");
    assert!(compiler.status.success(), "cannot identify build compiler");
    println!(
        "cargo:rustc-env=WORKBENCH_BUILD_RUSTC={}",
        String::from_utf8(compiler.stdout).unwrap().trim()
    );
    println!(
        "cargo:rustc-env=WORKBENCH_BUILD_RUSTFLAGS={}",
        env::var("CARGO_ENCODED_RUSTFLAGS")
            .unwrap_or_default()
            .replace('\u{1f}', " ")
    );
    println!(
        "cargo:rustc-env=WORKBENCH_BUILD_PROFILE={}",
        env::var("PROFILE").unwrap()
    );
    println!(
        "cargo:rustc-env=WORKBENCH_BUILD_SOURCE_SHA256={}",
        lower_hex(&digest.finalize())
    );
    println!("cargo:rustc-env=WORKBENCH_BUILD_REVISION={}", revision);
    println!(
        "cargo:rustc-env=WORKBENCH_BUILD_TARGET={}",
        env::var("TARGET").unwrap()
    );
    let mut features: Vec<_> = env::vars()
        .filter_map(|(key, _)| key.strip_prefix("CARGO_FEATURE_").map(str::to_owned))
        .collect();
    features.sort();
    println!(
        "cargo:rustc-env=WORKBENCH_BUILD_FEATURES={}",
        features.join(",")
    );
}

/// Lowercase hexadecimal for digest bytes; `sha2` 0.11 outputs no longer implement `LowerHex`.
fn lower_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}
