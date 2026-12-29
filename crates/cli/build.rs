#[path = "src/build_revision.rs"]
mod revision;

use std::{env, path::PathBuf};

fn main() {
    println!("cargo::rerun-if-env-changed=MODEL_WORKBENCH_REVISION");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/build_revision.rs");

    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let root = manifest.ancestors().nth(2).expect("workspace layout");
    let explicit = match env::var("MODEL_WORKBENCH_REVISION") {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(env::VarError::NotUnicode(_)) => panic!("MODEL_WORKBENCH_REVISION must be UTF-8"),
    };
    let stamp = revision::resolve(root, explicit);
    if let Some(value) = stamp.revision {
        println!("cargo::rustc-env=MODEL_WORKBENCH_REVISION={value}");
    }
    for path in stamp.watch {
        let path = path.to_string_lossy();
        if !path.contains(['\n', '\r']) {
            println!("cargo::rerun-if-changed={path}");
        }
    }
}
