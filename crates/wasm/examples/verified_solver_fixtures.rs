//! Portable verified-check parity independently of the legacy fixture inventory.

use serde_json::{Value, json};

const PUBLISHING: &str = include_str!("../../../examples/structural-proof/publishing.model");
const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

fn add(cases: &mut Vec<Value>, request: Value) -> Value {
    let request = request.to_string();
    let expected: Value =
        serde_json::from_str(&model_workbench::wire::execute_json(&request)).unwrap();
    cases.push(json!({"request": request, "expected": expected}));
    expected
}

fn main() {
    let mut cases = Vec::new();
    let query = json!({
        "operation": "check_verified",
        "source": PUBLISHING,
        "scenario": "S",
        "property": "Valid",
        "solver": "auto",
    });
    let mut cutoff = query.clone();
    cutoff["options"] = json!({"work_limit": "0"});
    let cutoff = add(&mut cases, cutoff);
    assert_eq!(cutoff["report"]["result"]["verdict"], "cutoff");
    let supported = cfg!(feature = "owned-structural-solver");
    let expected_engine = if supported { "owned" } else { "exhaustive" };
    assert_eq!(
        cutoff["report"]["result"]["solver"]["selected"],
        expected_engine
    );

    if supported {
        let checked = add(&mut cases, query.clone());
        let result = &checked["report"]["result"];
        assert_eq!(result["verdict"], "holds");
        assert_eq!(result["evidence"]["basis"]["kind"], "checked_contradiction");
        let work: u64 = result["evidence"]["work"]["budget"]["used"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        for (limit, verdict) in [(work, "holds"), (work - 1, "cutoff")] {
            let mut bounded = query.clone();
            bounded["options"] = json!({"work_limit": limit.to_string()});
            let bounded = add(&mut cases, bounded);
            assert_eq!(bounded["report"]["result"]["verdict"], verdict);
            if verdict == "cutoff" {
                assert_eq!(
                    bounded["report"]["result"]["evidence"]["basis"]["reason"]["stage"],
                    "proof_checking"
                );
            }
        }

        let mut faulty = query;
        faulty["source"] =
            json!(PUBLISHING.replacen("implies (Granted(t, Review) in grants)", "implies true", 1));
        let violation = add(&mut cases, faulty);
        assert_eq!(violation["report"]["result"]["verdict"], "violation");
        assert_eq!(
            violation["report"]["result"]["evidence"]["basis"]["kind"],
            "typed_target_witness"
        );
        assert!(violation["report"]["instance_artifact"].is_string());

        let mut pinned = json!({
            "operation": "check_verified",
            "source": PUBLISHING,
            "scenario": "S",
            "property": "Valid",
            "solver": "auto",
            "instance": checked["report"]["instance_artifact"],
        });
        let result = add(&mut cases, pinned.clone());
        assert_eq!(
            result["report"]["result"]["solver"]["reason"],
            "pinned_configuration"
        );
        pinned["source"] = json!(format!("{PUBLISHING}\n"));
        let stale = add(&mut cases, pinned);
        assert_eq!(stale["ok"], false);

        let impossible = PUBLISHING.replace("scenario S", "fact Impossible = false\n  scenario S");
        let empty = add(
            &mut cases,
            json!({
                "operation": "check_verified",
                "source": impossible,
                "scenario": "S",
                "property": "Valid",
                "solver": "auto",
            }),
        );
        assert_eq!(
            empty["report"]["result"]["verdict"],
            "no_admissible_configuration"
        );
        assert_eq!(
            empty["report"]["result"]["evidence"]["basis"]["phase"],
            "facts"
        );
        assert!(empty["report"]["instance_artifact"].is_null());
    } else {
        let mut explicit = query;
        explicit["solver"] = json!("owned");
        assert_eq!(add(&mut cases, explicit)["error"]["kind"], "unsupported");
    }

    let temporal = add(
        &mut cases,
        json!({
            "operation": "check_verified",
            "source": FAIR_LOCK,
            "scenario": "Weak",
            "property": "NoStarvation",
            "solver": "exhaustive",
        }),
    );
    assert_eq!(temporal["report"]["result"]["verdict"], "violation");
    let replayed = add(
        &mut cases,
        json!({"operation": "replay", "source": FAIR_LOCK, "trace": temporal["report"]["trace"]}),
    );
    assert_eq!(replayed["ok"], true);
    println!("{}", serde_json::to_string(&cases).unwrap());
}
