#![cfg(feature = "report-schema")]

use std::{collections::BTreeSet, fs, path::Path};

use model_workbench_protocol::schema_catalog::ENTRIES;

#[test]
fn retained_inventory_and_bytes_match_the_registry() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let mut names = BTreeSet::new();
    let mut expected = BTreeSet::new();
    for entry in ENTRIES {
        assert!(names.insert(entry.name), "duplicate root {}", entry.name);
        if entry.retained {
            let file = format!("{}.json", entry.name);
            assert_eq!(
                entry.bytes().unwrap(),
                fs::read(root.join(&file)).unwrap(),
                "checked-in schema differs for {}",
                entry.name
            );
            expected.insert(file);
        }
    }
    let baseline = include_str!("fixtures/schema-roots.txt");
    assert_eq!(
        names,
        baseline.lines().collect(),
        "protocol export roots differ from the recorded inventory"
    );
    let actual = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(expected, actual);
}
