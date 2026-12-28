use serde_json::{Value, json};

pub(super) fn fixtures(cases: &mut Vec<Value>) {
    let mut bundle: Value = serde_json::from_str(include_str!(
        "../../../../examples/rollback/releases.bundle.json"
    ))
    .unwrap();
    let resolve = |cases: &mut Vec<Value>, entry: &str, bundle: &Value| {
        let result = super::add(
            cases,
            json!({"operation": "resolve_bundle", "entry": entry, "bundle": bundle}),
        );
        assert_eq!(result["report"]["kind"], "resolved_bundle", "{result}");
        result["report"]["source"].as_str().unwrap().to_owned()
    };
    let deployment = resolve(cases, "deployment", &bundle);
    let rollback = resolve(cases, "rollback", &bundle);
    let evaluate = |cases: &mut Vec<Value>, source: &str, property: &str| {
        let result = super::add(
            cases,
            json!({"operation": "check", "source": source, "scenario": "Small", "property": property}),
        );
        assert_eq!(result["report"]["outcome"], "violation", "{result}");
        result
    };
    let report = evaluate(cases, &deployment, "StaysAtV1");
    evaluate(cases, &rollback, "StaysAtV2");

    bundle["sources"][0]["source"] = "model Versions { enum Release { V1, V2, V3 } }".into();
    let updated = resolve(cases, "deployment", &bundle);
    let stale = super::add(
        cases,
        json!({"operation": "replay", "source": updated, "trace": report["report"]["trace"]}),
    );
    assert_eq!(stale["error"]["kind"], "invalid_replay", "{stale}");
}
