#![cfg(feature = "report-schema")]

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use model_workbench_protocol::schema_catalog::ENTRIES;
use serde_json::json;

#[test]
fn owned_enumeration_schema_exposes_the_page_limit() {
    let entry = ENTRIES
        .iter()
        .find(|entry| entry.name == "owned-enumeration-v1")
        .unwrap();
    let schema: serde_json::Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
    let limit = &schema["properties"]["limit"];
    assert_eq!(limit["minimum"], json!(1));
    assert_eq!(limit["maximum"], json!(128));
}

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

#[test]
fn portable_operations_cover_their_declared_request_and_reply_roots() {
    use model_workbench_protocol::{schema_catalog::Direction, wire::WIRE_OPERATION_ROOTS};
    use serde_json::Value;

    let mut roots = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut requests = BTreeMap::<_, BTreeSet<_>>::new();
    for operation in WIRE_OPERATION_ROOTS {
        assert!(names.insert(operation.name));
        let request = ENTRIES
            .iter()
            .find(|root| root.name == operation.request_root)
            .unwrap();
        let reply = ENTRIES
            .iter()
            .find(|root| root.name == operation.reply_root)
            .unwrap();
        assert!(matches!(request.direction, Direction::Deserialize));
        assert!(matches!(reply.direction, Direction::Serialize));
        requests
            .entry(request.name)
            .or_default()
            .insert(operation.name);
        roots.extend([request.name, reply.name]);
    }
    for (name, expected) in requests {
        let entry = ENTRIES.iter().find(|root| root.name == name).unwrap();
        let schema: Value = serde_json::from_slice(&entry.bytes().unwrap()).unwrap();
        let branches = schema["oneOf"]
            .as_array()
            .expect("wire request alternatives");
        let actual: BTreeSet<_> = branches
            .iter()
            .map(|branch| {
                branch["properties"]["operation"]["const"]
                    .as_str()
                    .expect("top-level wire tag")
            })
            .collect();
        assert_eq!(actual.len(), branches.len(), "duplicate wire tag in {name}");
        assert_eq!(actual, expected, "{name}");
    }
    assert_eq!(
        roots,
        ENTRIES
            .iter()
            .filter_map(|root| {
                (root.name.starts_with("wire-") && root.name != "wire-reply").then_some(root.name)
            })
            .collect()
    );
}
