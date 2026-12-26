use std::{fs, path::Path, process::Command};

const MODEL: &str = r"
model UnreadRelation {
    sig Item
    const unused: Rel<Item, Item>
    const selected: Bool
    predicate Impossible = selected and not selected
    predicate Pick = selected
    scenario S { scope Item = {a, b} }
    find instance Impossible in S expect not_found
    find instance Pick in S expect found
}
";

fn check(model: &Path, property: &str, arguments: &[&str], status: i32) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(model)
        .args(["--scenario", "S", "--property", property])
        .args(arguments)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(status), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn projected_generation_reports_candidate_scope_and_saves_a_complete_instance() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("unread.model");
    fs::write(&model, MODEL).unwrap();
    for (mode, coverage, count) in [("generic", "labeled", 32), ("projected", "projected", 2)] {
        let output = check(&model, "Impossible", &["--generation", mode], 0);
        assert!(output.contains("verdict=instance-not-found"), "{output}");
        assert!(output.contains(&format!("coverage={coverage}")), "{output}");
        assert!(
            output.contains(&format!("candidates_started={count} ")),
            "{output}"
        );
    }

    let instance = root.path().join("instance.json");
    let instance = instance.to_str().unwrap();
    check(
        &model,
        "Pick",
        &["--generation", "projected", "--instance-out", instance],
        0,
    );
    let pinned = check(&model, "Pick", &["--instance", instance], 0);
    assert!(
        pinned.contains("generation=pinned coverage=labeled"),
        "{pinned}"
    );
    assert!(pinned.contains("verdict=instance-found"), "{pinned}");
    check(
        &model,
        "Pick",
        &["--instance", instance, "--generation", "projected"],
        2,
    );
}
