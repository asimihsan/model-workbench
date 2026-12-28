use model_workbench_protocol::quality::manifest::Manifest;
use serde_json::{Value, json};

fn request(version: u8, operation: Value, expectation: Option<Value>) -> Value {
    let mut probe = json!({"id":"test","scenario":"S","property":"Progress","probe":operation});
    if let Some(expectation) = expectation {
        probe["expect"] = expectation;
    }
    json!({"schema":format!("model-workbench/quality-probes/v{version}"),"probes":[probe]})
}

fn decode(request: &Value) -> Result<Manifest, serde_json::Error> {
    Manifest::decode(request.to_string().as_bytes())
}

#[test]
fn keeps_legacy_and_current_requests_with_their_version_rules() {
    let actions = json!({"kind":"actions"});
    assert_eq!(
        decode(&request(1, actions.clone(), None))
            .unwrap()
            .schema
            .number(),
        1
    );
    assert!(decode(&request(2, actions.clone(), None)).is_err());
    let pending = json!({"kind":"holds_with_all_pending","bindings":"0002"});
    assert!(decode(&request(1, actions.clone(), Some(pending.clone()))).is_err());
    assert!(decode(&request(2, actions, Some(pending.clone()))).is_err());
    let trigger = json!({"kind":"trigger"});
    let confirmed = decode(&request(2, trigger, Some(pending))).unwrap();
    let round_trip = serde_json::to_value(confirmed).unwrap();
    assert_eq!(round_trip["probes"][0]["expect"]["bindings"], "2");

    let branch = json!({"kind":"branch","source_sha256":"exact","start":4,"end":8});
    let arms = json!({"kind":"holds_with_visited_arms","arms":[0,63]});
    assert!(decode(&request(2, branch.clone(), Some(arms.clone()))).is_err());
    let confirmed = decode(&request(3, branch, Some(arms))).unwrap();
    assert_eq!(confirmed.schema.number(), 3);
}

#[test]
fn rejects_duplicate_ids_keys_null_and_invalid_arms() {
    let mut doc = request(1, json!({"kind":"actions"}), None);
    let duplicate = doc["probes"][0].clone();
    doc["probes"].as_array_mut().unwrap().push(duplicate);
    assert!(decode(&doc).is_err());

    let trigger = json!({"kind":"trigger"});
    assert!(decode(&request(2, trigger, Some(Value::Null))).is_err());
    assert!(Manifest::decode(br#"{"schema":"model-workbench/quality-probes/v1","probes":[{"id":"x","scenario":"S","property":"I","probe":{"kind":"trigger","kind":"actions"}}]}"#).is_err());

    for arms in [json!([]), json!([0, 0]), json!([64])] {
        let branch = json!({"kind":"branch","source_sha256":"exact","start":4,"end":8});
        let expectation = json!({"kind":"holds_with_visited_arms","arms":arms});
        assert!(decode(&request(3, branch, Some(expectation))).is_err());
    }
}

#[test]
fn nested_structures_have_the_shapes_advertised_by_the_schema() {
    let witness = json!({"kind":"witness","trace":"trace.json","required":[["deliver",[]]]});
    assert!(decode(&request(1, witness, None)).is_err());

    let trigger = json!({"kind":"trigger"});
    let invalid = json!({
        "kind":"holds_with_entity_pending",
        "projection":{
            "sort":"Person", "entities":["A"], "map":"waiting",
            "pending":{"kind":"atom","value":["Status","Waiting"]},
            "completed":{"kind":"atom","value":{"sort":"Status","name":"Completed"}}
        },
    });
    assert!(decode(&request(3, trigger, Some(invalid))).is_err());
}
