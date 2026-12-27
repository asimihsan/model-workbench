use std::{fs, process::Command};

#[test]
fn available_owned_solver_does_not_change_the_exhaustive_default() {
    let enabled = cfg!(feature = "owned-structural-solver");
    if let Ok(expected) = std::env::var("MODEL_WORKBENCH_EXPECT_OWNED") {
        assert_eq!(expected, if enabled { "1" } else { "0" });
    }
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("flags.model");
    fs::write(
        &file,
        "model Flags {
            const flag: Bool
            fact Legal = flag
            invariant Valid = flag
            scenario S {}
            check Valid in S
        }",
    )
    .unwrap();
    let check = |extra: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&file)
            .args(["--scenario", "S", "--property", "Valid", "--json"])
            .args(extra)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
        (output.status.code(), report)
    };
    let (status, ordinary) = check(&[]);
    assert_eq!(status, Some(0));
    assert_eq!(ordinary["schema"], "model-workbench/check/v1");
    assert_eq!(ordinary["result"]["verdict"], "holds");

    let (status, owned) = check(&["--solver", "owned"]);
    assert_eq!(owned["schema"], "model-workbench/owned-structural-check/v1");
    if enabled {
        assert_eq!(status, Some(0));
        assert_eq!(owned["outcome"], "holds");
    } else {
        assert_eq!(status, Some(2));
        assert_eq!(owned["diagnostic"]["kind"], "unsupported");
    }
}
