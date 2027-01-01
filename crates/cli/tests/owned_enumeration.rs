use std::{
    fs,
    process::{Command, Output},
};

const SOURCE: &str = "model Pages {
    const x: Bool
    const y: Bool
    predicate P = true
    scenario S {}
    find instance P in S
}";

fn command(model: &std::path::Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    command
        .arg("enumerate")
        .arg(model)
        .args(["--scenario", "S", "--property", "P"]);
    command
}

fn assert_exit(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn enumeration_help_only_advertises_cursor_paths_when_available() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args(["enumerate", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success(), "{help:?}");
    let help = String::from_utf8(help.stdout).unwrap();
    assert_eq!(
        help.contains("cursor"),
        cfg!(feature = "owned-structural-solver"),
        "{help}"
    );
    assert!(help.contains("Resume after a saved instance"), "{help}");
}

#[test]
fn explicit_owned_enumeration_requires_an_owned_build() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("pages.model");
    fs::write(&model, SOURCE).unwrap();
    let output = command(&model)
        .args(["--solver", "owned"])
        .output()
        .unwrap();
    if cfg!(feature = "owned-structural-solver") {
        assert_exit(&output, 0);
    } else {
        assert_exit(&output, 2);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("does not include the owned solver")
        );
    }
}

#[cfg(feature = "owned-structural-solver")]
mod owned {
    use model_workbench_protocol::{
        Value,
        owned_enumeration::{Completion, Cursor, Cutoff, Report, schema},
    };

    use super::*;

    fn decode(output: &Output, code: i32) -> Report {
        assert_exit(output, code);
        let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let schema = serde_json::to_value(schema()).unwrap();
        jsonschema::validator_for(&schema)
            .unwrap()
            .validate(&data)
            .unwrap();
        Report::decode(&output.stdout).unwrap()
    }

    #[test]
    fn matches_the_complete_boolean_product_and_retries_terminal_proof() {
        let directory = tempfile::tempdir().unwrap();
        let model = directory.path().join("pages.model");
        fs::write(&model, SOURCE).unwrap();
        let invoke = || {
            let mut invocation = command(&model);
            invocation.args(["--solver", "owned", "--limit", "2"]);
            invocation
        };
        let first_dir = directory.path().join("first");
        let first = decode(
            &invoke().arg("--out-dir").arg(&first_dir).output().unwrap(),
            0,
        );
        assert_eq!(first.completion, Completion::More);
        assert_eq!(first.start_position, 0);
        let cursor_path = first_dir.join(first.cursor_file.as_ref().unwrap());
        let cursor = Cursor::decode(&fs::read(&cursor_path).unwrap()).unwrap();
        assert_eq!(Some(&cursor), first.next_cursor.as_ref());
        assert_eq!(cursor.position, 2);
        assert_exit(
            &invoke().arg("--out-dir").arg(&first_dir).output().unwrap(),
            2,
        );
        let second = decode(
            &invoke().arg("--after").arg(&cursor_path).output().unwrap(),
            0,
        );
        assert_eq!(second.completion, Completion::Exhausted);
        assert_eq!(second.start_position, 2);
        assert!(second.work.proof_verification.0 > 0 && second.work.prefix.0 > 0);
        assert_eq!(
            second.work.used.0,
            second.work.search.0
                + second.work.typed_verification.0
                + second.work.proof_verification.0
        );
        let mut assignments = first
            .configurations
            .iter()
            .chain(&second.configurations)
            .map(|row| {
                row.artifact
                    .payload
                    .instance
                    .bindings
                    .iter()
                    .map(|binding| match &binding.value {
                        Value::Bool(value) => *value,
                        other => panic!("unexpected Boolean assignment {other:?}"),
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        assignments.sort();
        assert_eq!(
            assignments,
            [
                vec![false, false],
                vec![false, true],
                vec![true, false],
                vec![true, true]
            ]
        );

        let incomplete = decode(
            &invoke()
                .arg("--after")
                .arg(&cursor_path)
                .arg("--work-limit")
                .arg((second.work.used.0 - 1).to_string())
                .output()
                .unwrap(),
            3,
        );
        assert_eq!(
            incomplete.completion,
            Completion::Cutoff {
                reason: Cutoff::ProofChecking
            }
        );
        assert_eq!(incomplete.configurations.len(), 2);
        let retry = directory.path().join("retry.json");
        fs::write(
            &retry,
            serde_json::to_vec(&incomplete.next_cursor.unwrap()).unwrap(),
        )
        .unwrap();
        let last = decode(&invoke().arg("--after").arg(retry).output().unwrap(), 0);
        assert_eq!(last.start_position, 4);
        assert_eq!(last.completion, Completion::Exhausted);
        assert!(last.configurations.is_empty() && last.next_cursor.is_none());

        assert_exit(
            &command(&model)
                .arg("--after")
                .arg(&cursor_path)
                .output()
                .unwrap(),
            2,
        );
        assert_exit(
            &invoke()
                .arg("--after")
                .arg(first_dir.join("instance-001.json"))
                .output()
                .unwrap(),
            2,
        );
        fs::write(&model, format!("{SOURCE}\n")).unwrap();
        assert_exit(
            &invoke().arg("--after").arg(cursor_path).output().unwrap(),
            2,
        );
    }
}
