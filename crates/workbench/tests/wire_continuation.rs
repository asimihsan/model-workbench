// SPDX-License-Identifier: MPL-2.0

use model_workbench::wire::{Session, execute_json};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write;

const SOURCE: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");

fn response(session: &mut Session, request: &Value) -> Value {
    let request = request.to_string();
    let retained = session.execute_json(&request);
    assert_eq!(retained, execute_json(&request));
    serde_json::from_str(&retained).unwrap()
}

#[test]
fn wire_choices_bind_selection_and_replay_to_the_same_original_trace() {
    let mut session = Session::default();
    let queried = response(
        &mut session,
        &json!({
            "operation": "check", "source": SOURCE, "scenario": "ScheduledRetry",
            "property": "DeliveredAfterAcceptance",
        }),
    );
    let original = &queried["report"];
    assert_eq!(original["outcome"], "violation");
    let mut input = json!({
        "operation": "continuation", "source": SOURCE, "scenario": "ScheduledRetry",
        "property": "DeliveredAfterAcceptance", "instance": original["instance_artifact"],
        "trace": original["trace"], "through": 1,
        "command": {"kind": "choices", "limit": 4},
    });
    let listed = response(&mut session, &input);
    assert_eq!(listed["ok"], true, "{listed}");
    let choices = &listed["report"];
    assert_eq!(choices["kind"], "continuation_choices");
    let mut expected_identity = String::new();
    for byte in Sha256::digest(original["trace"].as_str().unwrap().as_bytes()) {
        write!(expected_identity, "{byte:02x}").unwrap();
    }
    assert_eq!(choices["trace_sha256"], expected_identity);
    assert_eq!(choices["through"], 1);
    assert_eq!(choices["completeness"], "complete");
    assert_eq!(choices["choices"].as_array().unwrap().len(), 4);

    let mut outcomes = std::collections::BTreeSet::new();
    for selected in choices["choices"].as_array().unwrap() {
        input["command"] = json!({"kind": "check", "selected": selected});
        let branch = response(&mut session, &input);
        assert_eq!(branch["ok"], true, "{branch}");
        let report = &branch["report"];
        assert_eq!(report["kind"], "continuation_check");
        assert_eq!(report["trace_sha256"], choices["trace_sha256"]);
        assert_eq!(report["selected"], *selected);
        assert_eq!(report["through"], 1);
        outcomes.insert(report["outcome"].as_str().unwrap().to_owned());
        if report["outcome"] == "fair_failure" {
            let trace = report["failure_trace"].as_str().unwrap();
            let replay = response(
                &mut session,
                &json!({
                    "operation": "replay", "source": SOURCE, "trace": trace,
                }),
            );
            assert_eq!(replay["ok"], true, "{replay}");
            assert_eq!(replay["report"]["witness"]["steps"][1], *selected);
            let changed_bytes = format!("{trace}\n");
            let changed = response(
                &mut session,
                &json!({
                    "operation": "replay", "source": SOURCE, "trace": changed_bytes,
                }),
            );
            assert_eq!(changed["ok"], true, "{changed}");
            assert_eq!(changed["report"]["witness"], replay["report"]["witness"]);
            for (bytes, result) in [(trace, &replay), (changed_bytes.as_str(), &changed)] {
                let mut digest = String::new();
                for byte in Sha256::digest(bytes.as_bytes()) {
                    write!(digest, "{byte:02x}").unwrap();
                }
                assert_eq!(result["report"]["trace_sha256"], digest);
            }
            assert_ne!(
                changed["report"]["trace_sha256"],
                replay["report"]["trace_sha256"]
            );
        } else {
            assert!(report["failure_trace"].is_null());
        }
    }
    assert_eq!(
        outcomes,
        ["discharged", "fair_failure", "no_fair_failure"]
            .map(str::to_owned)
            .into()
    );

    let named = &choices["choices"][0];
    input["command"] = json!({
        "kind": "check",
        "selected": [named["action"], named["arguments"], named["destination"]],
    });
    assert_eq!(response(&mut session, &input)["error"]["kind"], "input");
    input["command"] = json!({"kind": "check", "selected": named});
    let argument = &named["arguments"][0];
    input["command"]["selected"]["arguments"][0] = json!([argument["name"], argument["value"]]);
    assert_eq!(response(&mut session, &input)["error"]["kind"], "input");

    input["command"] = json!({"kind": "choices", "limit": 2});
    let listed = response(&mut session, &input);
    assert_eq!(listed["report"]["completeness"], "truncated");
    input["work_limit"] = json!("0");
    let capped = response(&mut session, &input);
    assert_eq!(capped["report"]["completeness"], "cutoff");
    assert_eq!(capped["report"]["choices"], json!([]));
    input["work_limit"] = json!(0);
    let malformed = response(&mut session, &input);
    assert_eq!(malformed["error"]["kind"], "input");

    input["work_limit"] = Value::Null;
    input["source"] = json!(format!("{SOURCE}\n"));
    let stale = response(&mut session, &input);
    assert_eq!(stale["error"]["kind"], "invalid_replay");
    input["source"] = json!(SOURCE);
    assert_eq!(
        response(&mut session, &input)["report"]["completeness"],
        "truncated"
    );
}
