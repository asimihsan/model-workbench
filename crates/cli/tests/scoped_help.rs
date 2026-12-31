use std::process::Command;

const CLI: &str = env!("CARGO_BIN_EXE_model-workbench");

#[test]
fn each_public_command_explains_itself_without_opening_inputs() {
    for (command, option) in [
        ("check", "--solver"),
        ("check-recording", "--recording"),
        ("check-recording", "--explain-path"),
        ("review", "review verify"),
        ("compare", "--scenario"),
        ("compare-runs", "BEFORE AFTER"),
        ("contrast", "--mode"),
        ("enumerate", "--after"),
        ("sensitivity", "--events"),
        ("refine", "--abstract-scenario"),
        ("replay-refinement", "EVIDENCE"),
        ("replay-proof", "--phase"),
        ("replay", "--explain-guards"),
        ("bundle", "MANIFEST ENTRY"),
        ("quality", "MODEL MANIFEST"),
        ("inspect-property", "--influence"),
        ("fairness", "--reuse-graph"),
    ] {
        for flag in ["--help", "-h"] {
            let output = Command::new(CLI).args([command, flag]).output().unwrap();
            assert!(output.status.success(), "{command}: {output:?}");
            assert!(output.stderr.is_empty(), "{command}: {output:?}");
            let text = String::from_utf8(output.stdout).unwrap();
            let usage = text.split("Examples:").next().unwrap();
            let forms = usage
                .lines()
                .map(|line| line.strip_prefix("Usage: ").unwrap_or(line))
                .filter(|line| line.starts_with("model-workbench "));
            let forms: Vec<_> = forms.collect();
            assert!(!forms.is_empty(), "{command}: {text}");
            assert!(
                forms
                    .iter()
                    .all(|line| line.split_whitespace().nth(1) == Some(command)),
                "{command}: {text}"
            );
            assert!(text.contains(option), "{command}: {text}");
        }
    }
    let output = Command::new(CLI)
        .args(["unknown", "--help"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}
