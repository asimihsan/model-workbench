use std::{fs, process::Command};

const SOURCE: &str = r"
model Handoff {
    enum Replica { Left, Right }
    var cached: TotalMap<Replica, Bool>
    init { cached == (map r in Replica: false) }
    action publish(r: Replica) when not cached[r] {
        cached := put(cached, r, true)
    }
    invariant Empty = all r in Replica: not cached[r]
    scenario S {}
    check Empty in S expect violation
}
";

#[test]
fn replay_prints_only_the_changed_map_entry_and_keeps_the_artifact() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("handoff.model");
    let trace = directory.path().join("trace.json");
    fs::write(&model, SOURCE).unwrap();
    let cli = env!("CARGO_BIN_EXE_model-workbench");
    let output = Command::new(cli)
        .arg("check")
        .arg(&model)
        .args(["--scenario", "S", "--property", "Empty", "--trace"])
        .arg(&trace)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let bytes = fs::read(&trace).unwrap();
    let output = Command::new(cli)
        .arg("replay")
        .arg(&model)
        .arg(&trace)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("initial cached={Left: false, Right: false}"),
        "{text}"
    );
    assert!(
        text.contains("1. publish(r=Left) -> cached[Left]=true"),
        "{text}"
    );
    assert_eq!(fs::read(&trace).unwrap(), bytes);
    let doc = model_workbench::prepare(SOURCE).unwrap();
    let verified = model_workbench::replay(&doc, &bytes, None).unwrap();
    assert_eq!(
        verified.witness.steps[0].destination[0].value.to_string(),
        "{Left: true, Right: false}"
    );
}
