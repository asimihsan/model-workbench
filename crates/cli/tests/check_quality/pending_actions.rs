use std::{fs, path::Path, process::Command};

const GARDEN: &str = include_str!("../../../../examples/outcome-inventory/garden.model");

fn review(path: &Path, budget: &str, code: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(path)
        .args([
            "--scenario",
            "HailWithShed",
            "--property",
            "BedIsWatered",
            "--quality",
            "--work-limit",
            budget,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn an_action_after_the_response_does_not_exercise_the_pending_obligation() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("garden.model");
    fs::write(&path, GARDEN).unwrap();
    let original = review(&path, "100000", 0);
    assert!(original.contains("verdict=violation"), "{original}");
    assert!(
        original.contains("action hailFalls while_pending=observed"),
        "{original}"
    );

    let late = GARDEN
        .replace(
            "action hailFalls() when hailPossible and not hailed",
            "action hailFalls() when watered and hailPossible and not hailed",
        )
        .replace(
            "check BedIsWatered in HailWithShed expect violation",
            "check BedIsWatered in HailWithShed expect holds",
        );
    assert_ne!(GARDEN, late);
    fs::write(&path, late).unwrap();
    let qualified = review(&path, "100000", 0);
    assert!(qualified.contains("verdict=holds"), "{qualified}");
    assert!(
        qualified.contains("action hailFalls status=changing"),
        "{qualified}"
    );
    assert!(
        qualified.contains("action hailFalls while_pending=absent named=0 discharging=0"),
        "{qualified}"
    );
    assert!(
        qualified.contains("action water while_pending=observed named=1 discharging=1"),
        "{qualified}"
    );

    let incomplete = review(&path, "0", 3);
    assert!(incomplete.contains("cutoff"), "{incomplete}");
    assert!(!incomplete.contains("while_pending=absent"), "{incomplete}");
}

#[test]
fn pending_action_quality_identifies_the_interrupted_temporal_phase() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("garden.model");
    fs::write(&path, GARDEN).unwrap();
    for (budget, phase, graph_complete) in [
        ("80", "graph-construction", false),
        ("340", "response-scan", true),
    ] {
        let quality = review(&path, budget, 3);
        assert!(
            quality.contains(&format!("verdict=cutoff work={budget}")),
            "{quality}"
        );
        assert!(
            quality.contains(&format!(
                "temporal_cutoff_phase={phase} graph_complete={graph_complete}"
            )),
            "{quality}"
        );
        assert!(!quality.contains("while_pending=absent"), "{quality}");
    }
    let before_graph = review(&path, "0", 3);
    assert!(
        !before_graph.contains("temporal_cutoff_phase="),
        "{before_graph}"
    );
    let complete = review(&path, "100000", 0);
    assert!(!complete.contains("temporal_cutoff_phase="), "{complete}");
    assert!(
        complete.contains("action hailFalls while_pending=observed"),
        "{complete}"
    );
}
