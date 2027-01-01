use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn batch_mode_conflict_wins_over_a_missing_style() {
    let temp = tempfile::tempdir().unwrap();
    let output = run(
        temp.path(),
        &[
            "check",
            "missing.model",
            "--all",
            "--mermaid",
            "result.mmd",
            "--diagram-style",
            "missing-style.json",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("--all cannot be combined with --mermaid"),
        "{error}"
    );
    assert_eq!(temp.path().read_dir().unwrap().count(), 0);
}

#[test]
fn a_valid_diagram_request_loads_style_before_source_or_search() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("bad-style.json"), r#"{"unknown": 1}"#).unwrap();
    for command in [
        &[
            "check",
            "missing.model",
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
        ][..],
        &["replay", "missing.model", "missing.trace"][..],
    ] {
        let args = [command, &["--mermaid", "result.mmd", "--work-limit", "0"]].concat();
        let missing = run(
            temp.path(),
            &[args.as_slice(), &["--diagram-style", "missing-style.json"]].concat(),
        );
        assert_eq!(missing.status.code(), Some(2), "{missing:?}");
        assert!(missing.stdout.is_empty(), "{missing:?}");
        let error = String::from_utf8_lossy(&missing.stderr);
        assert!(error.contains("missing-style.json"), "{error}");
        assert!(!error.contains("missing.model"), "{error}");

        let invalid = run(
            temp.path(),
            &[args.as_slice(), &["--diagram-style", "bad-style.json"]].concat(),
        );
        assert_eq!(invalid.status.code(), Some(2), "{invalid:?}");
        assert!(invalid.stdout.is_empty(), "{invalid:?}");
        let error = String::from_utf8_lossy(&invalid.stderr);
        assert!(error.contains("diagram style"), "{error}");
        assert!(!error.contains("missing.model"), "{error}");
    }
    assert_eq!(temp.path().read_dir().unwrap().count(), 1);
}

#[test]
fn replay_rejects_two_explanation_modes_before_reading_files() {
    let temp = tempfile::tempdir().unwrap();
    let output = run(
        temp.path(),
        &[
            "replay",
            "missing.model",
            "missing.trace",
            "--explain-fairness",
            "--explain-guards",
            "10",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("cannot be used with"), "{error}");
    assert!(
        error.contains("--explain-fairness") && error.contains("--explain-guards"),
        "{error}"
    );
    assert_eq!(temp.path().read_dir().unwrap().count(), 0);
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]

    #[test]
    fn diagram_mode_conflicts_win_at_every_option_order(
        order in proptest::strategy::Strategy::prop_shuffle(proptest::strategy::Just(vec![0, 1, 2, 3])),
        work_limit in proptest::sample::select(vec!["0", "1", "18446744073709551615"]),
        replay in proptest::bool::ANY,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let (mut args, conflict, expected) = if replay {
            (
                vec!["replay", "missing.model", "missing.trace"],
                &["--shorten-loop", "shortened.trace"][..],
                "--shorten-loop cannot be combined with diagram options",
            )
        } else {
            (
                vec!["check", "missing.model"],
                &["--all"][..],
                "--all cannot be combined with --mermaid",
            )
        };
        let options = [
            conflict,
            &["--mermaid", "result.mmd"],
            &["--diagram-style", "missing-style.json"],
            &["--work-limit", work_limit],
        ];
        for index in order {
            args.extend(options[index]);
        }
        let result = run(temp.path(), &args);
        proptest::prop_assert_eq!(result.status.code(), Some(2));
        proptest::prop_assert!(result.stdout.is_empty(), "{result:?}");
        let error = String::from_utf8_lossy(&result.stderr);
        proptest::prop_assert!(error.contains(expected), "{error}");
        proptest::prop_assert_eq!(temp.path().read_dir().unwrap().count(), 0);
    }
}
