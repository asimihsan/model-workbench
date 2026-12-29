use std::process::Command;

fn cutoff(options: &[&str], limit: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .args([
            "check",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../workbench/tests/fixtures/start_choice.model"
            ),
        ])
        .args(options)
        .args(["--work-limit", limit])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn completion_of_initial_states_is_measured_separately_from_graph_size() {
    for selector in [
        &["--all"][..],
        &["--all", "--verdict-words"],
        &["--scenario", "S", "--property", "NothingLost"],
    ] {
        let mut enumerate = selector.to_vec();
        enumerate.extend(["--execution", "enumerate"]);
        let partial = cutoff(&enumerate, "10000");
        assert!(partial.contains("phase=initialization"), "{partial}");
        assert!(
            partial.contains("initial_states_complete=false"),
            "{partial}"
        );
        if selector.contains(&"--all") {
            assert_eq!(partial.lines().count(), 2, "{partial}");
            let prefix = if selector.contains(&"--verdict-words") {
                assert!(
                    partial
                        .lines()
                        .next()
                        .unwrap()
                        .ends_with("expect=holds judgement=unresolved")
                );
                "verdict=cutoff "
            } else {
                "cutoff "
            };
            assert!(partial.starts_with(prefix), "{partial}");
            assert!(
                partial.contains("initialization_fallback=requested_enumeration"),
                "{partial}"
            );
        } else {
            assert!(
                partial.contains("initialization fallback: enumeration requested"),
                "{partial}"
            );
        }
        let early = cutoff(&enumerate, "1");
        assert!(!early.contains("phase=initialization"), "{early}");
        let late = cutoff(selector, "8000");
        assert!(!late.contains("phase=initialization"), "{late}");
    }
}
