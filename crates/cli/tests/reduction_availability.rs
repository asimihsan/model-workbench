use std::process::Command;

#[test]
fn help_advertises_reduction_only_when_built_in() {
    let cli = env!("CARGO_BIN_EXE_model-workbench");
    let help = Command::new(cli).arg("--help").output().unwrap();
    assert!(help.status.success());
    let usage = String::from_utf8(help.stdout).unwrap();
    let expected = std::env::var_os("WORKBENCH_EXPECT_DEFAULT_REDUCTION").is_some()
        || cfg!(feature = "behavioral-reduction-study");
    let check = Command::new(cli)
        .args(["check", "--help"])
        .output()
        .unwrap();
    assert!(check.status.success());
    let scoped = String::from_utf8(check.stdout).unwrap();
    for flag in [
        "--reduce-safety",
        "--symmetry-class",
        "--analysis-work-limit",
        "--binding-strategy",
        "--empty-cache-limits",
    ] {
        assert!(!usage.contains(flag), "global help repeats {flag}");
        assert_eq!(scoped.contains(flag), expected, "check help: {flag}");
    }
    assert!(!usage.contains("--explain-search"));
    let inspection = Command::new(cli)
        .args(["inspect-property", "--help"])
        .output()
        .unwrap();
    assert!(inspection.status.success());
    let inspection = String::from_utf8(inspection.stdout).unwrap();
    assert_eq!(inspection.contains("--explain-search"), expected);

    #[cfg(not(feature = "behavioral-reduction-study"))]
    {
        for (operation, flag) in [
            ("check", "--reduce-safety"),
            ("check", "--binding-strategy"),
            ("check", "--empty-cache-limits"),
            ("inspect-property", "--explain-search"),
        ] {
            let unsupported = Command::new(cli)
                .args([operation, "absent.model", flag])
                .output()
                .unwrap();
            assert_eq!(unsupported.status.code(), Some(2));
            assert!(
                String::from_utf8(unsupported.stderr)
                    .unwrap()
                    .contains("built without certified safety reduction support")
            );
        }
    }
}

#[cfg(feature = "behavioral-reduction-study")]
#[test]
fn binding_strategy_reports_a_missing_value_before_reading_the_model() {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args([
            "check",
            "absent.model",
            "--reduce-safety",
            "--binding-strategy",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains("a value is required for '--binding-strategy <METHOD>'"),
        "{diagnostic}"
    );
}
