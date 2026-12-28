use serde_json::{Value, json};

pub(super) fn fixtures(cases: &mut Vec<Value>) {
    let original: Value = serde_json::from_str(include_str!(
        "../../../../examples/rollback/releases.bundle.json"
    ))
    .unwrap();
    let mut changed = original.clone();
    changed["sources"][0]["source"] = "model Versions { enum Release { V1, V2, V3 } }".into();

    for (entry, property, expected_action) in [
        ("deployment", "StaysAtV1", "upgrade"),
        ("rollback", "StaysAtV2", "rollBack"),
    ] {
        let before = resolve(cases, &original, entry);
        let original = check_and_replay(cases, &before, property, expected_action);

        let after = resolve(cases, &changed, entry);
        assert_ne!(before, after);
        let stale = super::add(
            cases,
            json!({"operation": "replay", "source": after, "trace": original["trace"]}),
        );
        assert_eq!(stale["error"]["kind"], "invalid_replay", "{stale}");
        assert!(
            stale["error"]["message"]
                .as_str()
                .unwrap()
                .contains("trace source digest does not match this model"),
            "{stale}"
        );
        let updated = check_and_replay(cases, &after, property, expected_action);
        assert_eq!(original["witness"], updated["witness"]);
    }
}

fn resolve(cases: &mut Vec<Value>, bundle: &Value, entry: &str) -> String {
    let response = super::add(
        cases,
        json!({"operation": "resolve_bundle", "entry": entry, "bundle": bundle}),
    );
    assert_eq!(response["report"]["kind"], "resolved_bundle", "{response}");
    response["report"]["source"].as_str().unwrap().to_owned()
}

fn check_and_replay(
    cases: &mut Vec<Value>,
    source: &str,
    property: &str,
    expected_action: &str,
) -> Value {
    let response = super::add(
        cases,
        json!({"operation": "check", "source": source, "scenario": "Small", "property": property}),
    );
    let report = &response["report"];
    assert_eq!(report["outcome"], "violation", "{response}");
    assert_eq!(report["selection"]["scenario"], "Small");
    assert_eq!(report["selection"]["property"], property);
    let steps = report["witness"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0]["action"], expected_action);
    let replay = super::add(
        cases,
        json!({"operation": "replay", "source": source, "trace": report["trace"]}),
    );
    assert_eq!(replay["ok"], true, "{replay}");
    assert_eq!(replay["report"]["selection"], report["selection"]);
    assert_eq!(replay["report"]["witness"], report["witness"]);
    response["report"].clone()
}
