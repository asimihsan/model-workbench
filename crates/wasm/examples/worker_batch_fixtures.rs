//! Native reference for a mixed batch run through independent browser workers.

use std::{env, fs, io};

use model_workbench::wire::execute_json;
use serde_json::{Value, json};

const ORDER: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");
const INBOX: &str = include_str!("../../../examples/durable-inbox/durable_inbox.model");
const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

fn fixture(source: &str, scenario: &str, property: &str, limit: &str, outcome: &str) -> Value {
    let request = json!({
        "operation": "check",
        "source": source,
        "scenario": scenario,
        "property": property,
        "options": { "work_limit": limit },
    })
    .to_string();
    let response: Value = serde_json::from_str(&execute_json(&request)).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["report"]["outcome"], outcome, "{response}");
    let trace = &response["report"]["trace"];
    if matches!(outcome, "found" | "violation") {
        let trace = trace
            .as_str()
            .expect("a witnessed verdict must carry a trace");
        let request = json!({ "operation": "replay", "source": source, "trace": trace });
        let replayed: Value = serde_json::from_str(&execute_json(&request.to_string())).unwrap();
        assert_eq!(replayed["ok"], true, "{replayed}");
    } else {
        assert!(trace.is_null(), "unexpected trace for {outcome}");
    }
    json!({ "request": request, "expected": response })
}

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let model = args
        .next()
        .expect("pass the generated Small authorization model");
    assert!(args.next().is_none(), "one authorization model is required");
    let generated = fs::read_to_string(model)?;
    let mut authorization = generated
        .trim_end()
        .strip_suffix('}')
        .expect("complete model declaration")
        .to_owned();
    authorization.push_str("  check NoUnexpectedAdmin in Repaired expect holds\n}\n");

    let cases = [
        (
            ORDER,
            "ScheduledRetry",
            "DeliveredAfterAcceptance",
            "2000000",
            "violation",
        ),
        (INBOX, "Safe", "AtMostOnce", "2000000", "holds"),
        (LOCK, "Weak", "NoStarvation", "2000000", "violation"),
        (INBOX, "Forgotten", "AtMostOnce", "2000000", "violation"),
        (
            ORDER,
            "NeverForget",
            "DeliveredAfterAcceptance",
            "2000000",
            "holds",
        ),
        (INBOX, "Forgotten", "AtMostOnce", "1", "cutoff"),
        (LOCK, "Weak", "BothWaiting", "2000000", "found"),
        (INBOX, "LostEffect", "AckedEffect", "2000000", "violation"),
        (
            &authorization,
            "Repaired",
            "AuthorizationSafe",
            "500000000",
            "holds",
        ),
        (
            &authorization,
            "Repaired",
            "NoUnexpectedAdmin",
            "500000000",
            "holds",
        ),
    ];
    let fixtures: Vec<_> = cases
        .into_iter()
        .map(|(source, scenario, property, limit, expected)| {
            fixture(source, scenario, property, limit, expected)
        })
        .collect();
    for case in &fixtures[8..] {
        assert_eq!(case["expected"]["report"]["stats"]["states"], "40325");
        assert_eq!(case["expected"]["report"]["stats"]["named_edges"], "96426");
    }
    assert_eq!(fixtures[5]["expected"]["report"]["stats"]["work"], "1");
    serde_json::to_writer(io::stdout().lock(), &fixtures).map_err(io::Error::other)?;
    eprintln!(
        "10 native worker-batch fixtures verified, including two complete authorization graphs"
    );
    Ok(())
}
