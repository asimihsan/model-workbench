use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(root: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(root)
        .arg("review")
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn a_large_inventory_can_verify_one_exact_selection() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut source =
        String::from("model LargeReview { scenario S {} var bit: Bool init { not bit }\n");
    for index in 0..257 {
        source.push_str(&format!(
            "invariant Safe{index} = not bit\ncheck Safe{index} in S expect holds\n"
        ));
    }
    source.push('}');
    fs::write(root.join("design.model"), source).unwrap();
    let unfiltered = run(root, &["inventory", "design.model"]);
    assert_eq!(unfiltered.status.code(), Some(2), "{unfiltered:?}");
    let scope = ["--property", "Safe250", "--property", "Safe2"];
    let selected = run(root, &[&["inventory", "design.model"][..], &scope].concat());
    assert!(selected.status.success(), "{selected:?}");
    let decoded =
        model_workbench_protocol::review::scoped::ScopedInventory::decode(&selected.stdout)
            .unwrap();
    assert_eq!(decoded.entries.len(), 2);
    let inventory: serde_json::Value = serde_json::from_slice(&selected.stdout).unwrap();
    assert_eq!(
        inventory["header"]["schema"],
        "model-workbench/review-inventory/v4"
    );
    assert_eq!(
        inventory["selection"]["declared"].as_array().unwrap().len(),
        257
    );
    assert_eq!(inventory["entries"][0]["query"]["property"], "Safe2");
    assert_eq!(inventory["entries"][1]["query"]["property"], "Safe250");
    fs::write(root.join("inventory.json"), selected.stdout).unwrap();
    let draft = run(
        root,
        &[&["draft", "design.model", "inventory.json"][..], &scope].concat(),
    );
    assert!(draft.status.success(), "{draft:?}");
    let document = String::from_utf8(draft.stdout).unwrap();
    assert!(document.contains("2 of 257 declared checks"), "{document}");
    fs::write(
        root.join("review.md"),
        document.replace("workbench-pending:", "workbench-cite:"),
    )
    .unwrap();
    let verify = ["verify", "design.model", "inventory.json", "review.md"];
    let verified = run(root, &[&verify[..], &scope].concat());
    assert!(verified.status.success(), "{verified:?}");
    assert!(String::from_utf8_lossy(&verified.stdout).contains("2 of 257 declared checks"));
    let wrong_scope = run(root, &[&verify[..], &["--property", "Safe250"]].concat());
    assert_eq!(wrong_scope.status.code(), Some(2), "{wrong_scope:?}");
    assert!(wrong_scope.stdout.is_empty());
    let reordered = run(
        root,
        &[
            &verify[..],
            &["--property", "Safe2", "--property", "Safe250"],
        ]
        .concat(),
    );
    assert_eq!(reordered.status.code(), Some(2), "{reordered:?}");
    assert!(
        String::from_utf8_lossy(&reordered.stderr).contains("same declared selection"),
        "{reordered:?}"
    );
}

#[test]
fn sparse_scope_keeps_missing_combinations_and_rejects_inconsistent_selection() {
    use model_workbench_protocol::review::scoped::ScopedInventory;
    use serde_json::json;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(
        root.join("design.model"),
        r"
model Sparse {
    var ready: Bool
    init { not ready }
    invariant Before = not ready
    invariant Typed = ready or not ready
    scenario S {}
    scenario T {}
    check Before in S expect holds
    check Typed in T expect holds
}
",
    )
    .unwrap();
    let options = [
        "--scenario",
        "T",
        "--scenario",
        "S",
        "--property",
        "Before",
        "--property",
        "Typed",
    ];
    let output = run(
        root,
        &[&["inventory", "design.model"][..], &options].concat(),
    );
    assert!(output.status.success(), "{output:?}");
    let good = ScopedInventory::decode(&output.stdout).unwrap();
    assert_eq!(good.entries.len(), 2);
    assert_eq!(good.entries[0].query.property, "Before");
    assert_eq!(good.selection.missing_combinations.0, 2);

    let original: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    for (pointer, value) in [
        ("/selection/missing_combinations", json!("0")),
        ("/selection/filters/properties", json!(["Before"])),
        (
            "/selection/filters",
            json!({"scenarios":[],"properties":[]}),
        ),
    ] {
        let mut bad = original.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        assert!(
            ScopedInventory::decode(&serde_json::to_vec(&bad).unwrap()).is_err(),
            "{pointer}"
        );
    }
}
