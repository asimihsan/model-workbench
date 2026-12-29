use std::process::Command;

#[test]
fn help_advertises_reduction_only_when_built_in() {
    let cli = env!("CARGO_BIN_EXE_model-workbench");
    let help = Command::new(cli).arg("--help").output().unwrap();
    assert!(help.status.success());
    assert_eq!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("--reduce-safety"),
        std::env::var_os("WORKBENCH_EXPECT_DEFAULT_REDUCTION").is_some()
            || cfg!(feature = "behavioral-reduction-study")
    );

    #[cfg(not(feature = "behavioral-reduction-study"))]
    {
        let unsupported = Command::new(cli)
            .args(["check", "absent.model", "--reduce-safety"])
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
