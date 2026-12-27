use serde_json::{Value, json};

const SOURCE: &str = include_str!("../../../../examples/delivery-policy/order_delivery.model");

pub(super) fn fixtures(cases: &mut Vec<Value>) {
    let response = super::add(
        cases,
        json!({"operation": "check", "source": SOURCE, "scenario": "ScheduledRetry",
            "property": "DeliveredAfterAcceptance"}),
    );
    let original = &response["report"];
    assert_eq!(original["outcome"], "violation");
    let mut request = json!({
        "operation": "continuation", "source": SOURCE, "scenario": "ScheduledRetry",
        "property": "DeliveredAfterAcceptance", "instance": original["instance_artifact"],
        "trace": original["trace"], "through": 1,
        "command": {"kind": "choices", "limit": 4},
    });
    let listed = super::add(cases, request.clone());
    let choices = listed["report"]["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 4);
    let mut failures = 0;
    for selected in choices.iter() {
        request["command"] = json!({"kind": "check", "selected": selected});
        let selected_report = super::add(cases, request.clone());
        assert_eq!(selected_report["ok"], true, "{selected_report}");
        let report = &selected_report["report"];
        assert_eq!(report["trace_sha256"], listed["report"]["trace_sha256"]);
        if report["outcome"] == "fair_failure" {
            failures += 1;
            let verified = super::add(
                cases,
                json!({"operation":"replay", "source":SOURCE, "trace":report["failure_trace"]}),
            );
            assert_eq!(verified["report"]["witness"]["steps"][1], *selected);
        }
    }
    assert_eq!(failures, 2);

    request["command"] = json!({"kind": "choices", "limit": 2});
    let truncated = super::add(cases, request.clone());
    assert_eq!(truncated["report"]["completeness"], "truncated");
    request["work_limit"] = json!("0");
    let cutoff = super::add(cases, request.clone());
    assert_eq!(cutoff["report"]["completeness"], "cutoff");
    request["source"] = json!(format!("{SOURCE}\n"));
    assert_eq!(
        super::add(cases, request)["error"]["kind"],
        "invalid_replay"
    );
}
