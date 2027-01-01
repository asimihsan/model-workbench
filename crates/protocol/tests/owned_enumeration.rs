use model_workbench_protocol::owned_enumeration::Report;
use proptest::prelude::*;
use serde_json::{Value, json};

fn row(bindings: &[bool], digest_digit: char) -> Value {
    let bindings: Vec<_> = bindings
        .iter()
        .enumerate()
        .map(|(index, value)| json!({"name": format!("B{index}"), "value": {"kind": "bool", "value": value}}))
        .collect();
    json!({
        "artifact": {
            "version": 1,
            "sha256": digest_digit.to_string().repeat(64),
            "payload": {
                "source_sha256": "a".repeat(64),
                "model": "P",
                "origin_scenario": "S",
                "instance": {"scope": {}, "bindings": bindings}
            }
        },
        "file": null
    })
}

fn page() -> Value {
    json!({
        "schema": "model-workbench/owned-enumeration/v1",
        "revision": null,
        "source_sha256": "a".repeat(64),
        "scenario": "S",
        "property": "Target",
        "limit": 2,
        "start_position": 0,
        "completion": {"status": "more"},
        "work": {"limit": "200", "search": "80", "typed_verification": "20",
                 "proof_verification": "0", "used": "100", "prefix": "0"},
        "configurations": [row(&[false], 'b'), row(&[true], 'c')],
        "next_cursor": {
            "order_version": 1, "source_sha256": "a".repeat(64), "scenario": "S",
            "property": "Target", "formula_sha256": "d".repeat(64),
            "position": 2, "anchor_sha256": "e".repeat(64)
        },
        "cursor_file": null
    })
}

fn decode(value: &Value) -> Result<Report, serde_json::Error> {
    Report::decode(&serde_json::to_vec(value).unwrap())
}

#[test]
fn page_limit_boundaries_match_the_report_contract() {
    let mut report = page();
    report["completion"] = json!({"status": "no_instance"});
    report["work"]["proof_verification"] = json!("1");
    report["work"]["used"] = json!("101");
    report["configurations"] = json!([]);
    report["next_cursor"] = Value::Null;

    // Keep this empty page coherent at every limit so only the limit varies.
    for (limit, expected) in [(0, false), (1, true), (128, true), (129, false)] {
        report["limit"] = json!(limit);
        assert_eq!(decode(&report).is_ok(), expected, "page limit {limit}");
        let case = json!({
            "root": "owned-enumeration-v1",
            "text": report.to_string(),
            "expected": expected,
        });
        println!("SCHEMA_CASE {case}");
    }
}

proptest! {
    #[test]
    fn a_page_cannot_repeat_a_labeled_assignment(
        bits in proptest::collection::vec(any::<bool>(), 1..=8),
        changed in any::<usize>(),
    ) {
        let mut report = page();
        let mut distinct = bits.clone();
        let changed = changed % bits.len();
        distinct[changed] = !distinct[changed];
        let mut reordered = row(&distinct, 'c');
        reordered["artifact"]["payload"]["instance"]["bindings"]
            .as_array_mut().unwrap().reverse();
        report["configurations"] = json!([row(&bits, 'b'), reordered]);
        prop_assert!(decode(&report).is_ok());

        let mut duplicate = row(&bits, 'c');
        duplicate["artifact"]["payload"]["instance"]["bindings"].as_array_mut().unwrap().reverse();
        report["configurations"][1] = duplicate;
        prop_assert!(decode(&report).is_err());
    }
}

#[test]
fn rejects_invalid_shapes_and_page_metadata() {
    let report = page();
    assert!(decode(&report).is_ok());
    let mut saved = report.clone();
    saved["configurations"][0]["file"] = json!("instance-001.json");
    saved["configurations"][1]["file"] = json!("instance-002.json");
    saved["cursor_file"] = json!("cursor.json");
    assert!(decode(&saved).is_ok());

    for (path, replacement) in [
        (
            "/configurations/0/artifact/payload/instance",
            json!([{}, [
                {"name":"B0","value":{"kind":"bool","value":false}}
            ]]),
        ),
        ("/configurations/1/artifact/payload/model", json!("Another")),
        (
            "/configurations/1/artifact/payload/instance/scope",
            json!({"Other": ["A"]}),
        ),
        ("/configurations/1/artifact/sha256", json!("b".repeat(64))),
        ("/configurations/1/artifact/version", json!(2)),
        (
            "/configurations/1/artifact/payload/instance/bindings",
            json!([]),
        ),
        (
            "/configurations/1/artifact/payload/instance/bindings/0/name",
            json!("B1"),
        ),
        ("/configurations/1/file", json!("instance-003.json")),
        ("/cursor_file", json!("somewhere-else.json")),
        ("/next_cursor/formula_sha256", json!("not-a-digest")),
        ("/next_cursor/anchor_sha256", json!("not-a-digest")),
        (
            "/schema",
            json!({"model-workbench/owned-enumeration/v1": null}),
        ),
    ] {
        let mut tampered = saved.clone();
        *tampered.pointer_mut(path).unwrap() = replacement;
        assert!(decode(&tampered).is_err(), "{path}");
    }
}

#[test]
fn cursor_and_page_share_the_reconstruction_boundary() {
    use model_workbench_protocol::owned_enumeration::{Cursor, POSITION_LIMIT};

    let mut report = page();
    report["start_position"] = json!(POSITION_LIMIT - 3);
    report["next_cursor"]["position"] = json!(POSITION_LIMIT - 1);
    assert!(decode(&report).is_ok());

    report["start_position"] = json!(POSITION_LIMIT - 2);
    report["next_cursor"]["position"] = json!(POSITION_LIMIT);
    assert!(
        decode(&report).is_err(),
        "More requires space for another result"
    );

    report["start_position"] = json!(POSITION_LIMIT);
    report["configurations"] = json!([]);
    report["completion"] = json!({"status":"cutoff", "reason":"work"});
    assert!(decode(&report).is_ok());
    assert!(Cursor::decode(&serde_json::to_vec(&report["next_cursor"]).unwrap()).is_ok());

    report["next_cursor"]["order_version"] = json!(999);
    assert!(decode(&report).is_err());
    assert!(Cursor::decode(&serde_json::to_vec(&report["next_cursor"]).unwrap()).is_err());

    report["next_cursor"] = Value::Null;
    report["completion"] = json!({"status":"cutoff", "reason":"position"});
    assert!(decode(&report).is_ok());
    for position in [POSITION_LIMIT - 1, POSITION_LIMIT + 1] {
        report["start_position"] = json!(position);
        assert!(decode(&report).is_err());
    }
}
