use super::{MODEL, digest, gateway, prepare};

#[test]
fn selected_pair_preserves_every_row_and_only_replays_on_its_own_edit() {
    use serde_json::{Value, json};
    let shop = include_str!("../../../../examples/print-shop/print_shop.model");
    let call = |row: Value, limit: u64| -> Value {
        let request = json!({"operation":"relax_fairness","source":shop,
            "scenario":"RoutineInspection","property":"AllOrdersPrinted",
            "work_limit":limit.to_string(),"evidence_row":row});
        serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string())).unwrap()
    };
    let schema = serde_json::from_str(include_str!(
        "../../../../schemas/fairness-evidence-v1.json"
    ))
    .unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let full = gateway(5_000_000);
    let work = |key: &str| full[key].as_str().unwrap().parse::<u64>().unwrap();
    let total = work("check_work") + work("verified_replay_work");
    for limit in [0, total - 1, total] {
        let expected = gateway(limit);
        for row in [0, 1, 2, 3, 4, 63] {
            let reply = call(json!(row), limit);
            assert_eq!(reply["report"]["relaxation"], expected);
            let selected = &reply["report"]["selected_evidence"];
            validator.validate(selected).unwrap();
            model_workbench_protocol::fairness::relaxation::SelectedEvidence::decode(
                &serde_json::to_vec(selected).unwrap(),
            )
            .unwrap();
            assert_eq!(selected["ordinal"], row);
            let artifact = &selected["artifact"];
            let status = match row {
                4.. => "missing_row",
                _ if limit == 0 => "unresolved",
                0 | 2 => "no_violation",
                3 if limit < total => "replay_unavailable",
                _ => "pair",
            };
            assert_eq!(artifact["status"], status);
            if status == "pair" {
                let source = artifact["source"].as_str().unwrap();
                let trace = artifact["trace"].as_str().unwrap();
                let assessment = &expected["rows"][row as usize]["assessment"];
                assert_eq!(assessment["source_sha256"], digest(source.as_bytes()));
                assert_eq!(
                    assessment["result"]["replay"]["trace_sha256"],
                    digest(trace.as_bytes())
                );
                assert!(
                    model_workbench::replay(&prepare(source).unwrap(), trace.as_bytes(), None)
                        .is_ok()
                );
                assert!(
                    model_workbench::replay(&prepare(shop).unwrap(), trace.as_bytes(), None)
                        .is_err()
                );
            } else {
                assert_eq!(artifact, &json!({"status":status}));
            }
        }
    }
    for invalid in [Value::Null, json!(-1), json!(1.5), json!(64), json!("1")] {
        assert_eq!(call(invalid, 0)["ok"], false);
    }
}

#[test]
fn a_baseline_violation_exports_the_unmodified_model_and_trace() {
    use serde_json::{Value, json};
    let source = MODEL.replace("strong_fair(deliver())", "weak_fair(deliver())");
    let mut request = json!({"operation":"relax_fairness","scenario":"S","property":"Progress",
        "source":source,"work_limit":"5000000"});
    let run = |request: &Value| -> Value {
        serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string())).unwrap()
    };
    let plain = run(&request);
    assert!(plain["report"].get("selected_evidence").is_none());
    request["evidence_row"] = json!(0);
    let mut selected = run(&request);
    let pair = selected["report"]
        .as_object_mut()
        .unwrap()
        .remove("selected_evidence")
        .unwrap();
    assert_eq!(plain, selected);
    assert_eq!(pair["ordinal"], 0);
    assert_eq!(pair["artifact"]["source"], source);
    let trace = pair["artifact"]["trace"].as_str().unwrap();
    model_workbench::replay(&prepare(&source).unwrap(), trace.as_bytes(), None).unwrap();
}

#[test]
fn gateway_validates_raw_selected_evidence_ordinals() {
    use serde_json::{Value, json};
    let base = json!({
        "operation":"relax_fairness", "source":MODEL, "scenario":"S",
        "property":"Progress", "work_limit":"0",
    })
    .to_string();
    let run = |field: &str| -> Value {
        let request = format!(
            "{},\"evidence_row\":{field}}}",
            base.strip_suffix('}').unwrap()
        );
        serde_json::from_str(&model_workbench::wire::execute_json(&request)).unwrap()
    };
    assert_eq!(run("63")["report"]["selected_evidence"]["ordinal"], 63);
    for (field, reason) in [
        ("null", "invalid request:"),
        ("1.0", "invalid type: floating point"),
        ("1e0", "invalid type: floating point"),
        ("-0", "invalid type: floating point"),
        ("1.00000000000000001", "invalid type: floating point"),
        ("1,\"evidence_row\":2", "duplicate JSON key"),
        (
            "64",
            "invalid request: evidence_row must be between 0 and 63",
        ),
    ] {
        let response = run(field);
        assert_eq!(response["ok"], false, "{field}: {response}");
        let message = response["error"]["message"].as_str().unwrap();
        assert!(message.contains(reason), "{field}: {message}");
    }
}
