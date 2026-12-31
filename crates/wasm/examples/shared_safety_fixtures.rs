//! Verify the experimental shared-worker request against separate checks and replay.

#[cfg(feature = "shared-safety-study")]
fn main() {
    use model_workbench::{BatchCheckOptions, BatchCheckPlan, SolverMode, prepare};
    use serde_json::{Value, json};

    const INBOX: &str = include_str!("../../../examples/durable-inbox/durable_inbox.model");
    fn execute(request: &Value) -> Value {
        serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string())).unwrap()
    }

    let document = prepare(INBOX).unwrap();
    let mut cases = Vec::new();
    let mut add = |request: Value| {
        let response = execute(&request);
        cases.push(json!({ "request": request.to_string(), "expected": response }));
        response
    };
    let mut request = json!({
        "operation": "study_safety_batch",
        "source": INBOX,
        "filters": {
            "scenarios": ["Safe", "Forgotten"],
            "properties": ["AckedEffect", "Defined", "AtMostOnce"],
        },
        "work_limit": "5000000",
        "share_safety": false
    });
    let plan = BatchCheckPlan::prepare(
        &document,
        serde_json::from_value(request["filters"].clone()).unwrap(),
        BatchCheckOptions {
            share_safety: true,
            solver: Some(SolverMode::Exhaustive),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(plan.proposed_group_len(2), 2);
    let queries = (0..plan.selection().indices.len())
        .map(|position| plan.query(position).unwrap())
        .collect::<Vec<_>>();
    assert!(
        model_workbench::try_shared_verified_safety(
            &document,
            &queries[2..4],
            &plan.options().check,
            plan.options().solver,
        )
        .is_some(),
        "the public fixture must contain an eligible pair"
    );

    let mut observed_cutoff = false;
    let mut replayed = 0;
    for limit in ["5000000", "1"] {
        request["work_limit"] = json!(limit);
        request["share_safety"] = json!(false);
        let independent = add(request.clone());
        request["share_safety"] = json!(true);
        let shared = add(request.clone());
        assert_eq!(shared["ok"], true, "{shared}");
        let report = &shared["report"];
        assert_eq!(report["kind"], "study_safety_batch_v1");
        assert_eq!(report["source_sha256"], document.source_sha256());
        assert_eq!(report["work_limit_per_query"], limit);
        assert_eq!(independent["report"]["shared_groups"], "0");
        if limit == "5000000" {
            assert_eq!(report["shared_groups"], "1", "{report}");
        }
        assert_eq!(report["rows"], independent["report"]["rows"]);
        let rows = report["rows"].as_array().unwrap();
        assert_eq!(rows.len(), queries.len());
        for (row, query) in rows.iter().zip(&queries) {
            assert_eq!(row["query"]["property"], query.property);
            assert_eq!(row["query"]["scenario"], query.scenario);
            let single = execute(&json!({
                "operation": "check_verified", "solver": "exhaustive", "source": INBOX,
                "scenario": query.scenario, "property": query.property,
                "options": { "work_limit": limit },
            }));
            assert_eq!(single["ok"], true, "{single}");
            assert_eq!(row["check"]["result"], single["report"]["result"]);
            assert!(row.get("instance_artifact").is_none());
            observed_cutoff |= row["check"]["result"]["verdict"] == "cutoff";
            if let Some(trace) = row["trace"]["artifact"].as_str() {
                assert_eq!(trace, single["report"]["trace"]);
                let replay = add(json!({"operation":"replay","source":INBOX,"trace":trace}));
                assert_eq!(replay["ok"], true, "{replay}");
                replayed += 1;
            }
        }
    }
    assert!(observed_cutoff && replayed > 0);
    let fencing = include_str!("../../../examples/fencing/fencing.model");
    for solver in ["auto", "exhaustive"] {
        let group = add(
            json!({"operation":"study_safety_batch","source":fencing,"solver":solver,"include_instances":true,
            "share_safety":true,"filters":{"scenarios":["Safe"],
            "properties":["NoStaleWrites","GrantBlocksFirstOldWrite"]}}),
        );
        assert_eq!(group["report"]["shared_groups"], "1", "{group}");
        for (i, property) in ["NoStaleWrites", "GrantBlocksFirstOldWrite"]
            .into_iter()
            .enumerate()
        {
            let single = add(
                json!({"operation":"check_verified","source":fencing,"solver":solver,
                "scenario":"Safe","property":property}),
            );
            assert_eq!(single["ok"], true, "{single}");
            let row = &group["report"]["rows"][i];
            assert_eq!(row["check"]["result"], single["report"]["result"]);
            assert_eq!(row["trace"]["artifact"], single["report"]["trace"]);
            assert_eq!(
                row["instance_artifact"],
                single["report"]["instance_artifact"]
            );
            if i == 1 {
                assert!(row["instance_artifact"].is_string());
                let pinned = add(
                    json!({"operation":"check_verified","source":fencing,"solver":solver,
                   "scenario":"Safe","property":property,"instance":row["instance_artifact"]}),
                );
                assert_eq!(
                    pinned["report"]["result"]["solver"]["reason"],
                    "pinned_configuration"
                );
                assert_eq!(
                    pinned["report"]["pin_sha256"],
                    "547c0a7122a0476ad16ccbf0087eebae863503c22275274ec38685fad1e70998"
                );
                assert_eq!(pinned["report"]["result"]["verdict"], "violation");
            }
        }
    }
    for (field, bad) in [
        ("solver", json!({"auto":null})),
        ("solver", json!(null)),
        ("include_instances", json!("true")),
        ("work_limit", json!("01")),
        ("work_limit", json!(1)),
        ("work_limit", json!("18446744073709551615")),
        ("work_limit", json!("201000000")),
        ("filters", json!([[], []])),
        (
            "filters",
            json!({"scenarios":["NoSuchScenario"],"properties":[]}),
        ),
    ] {
        let mut invalid = request.clone();
        invalid[field] = bad;
        assert_eq!(add(invalid)["ok"], false);
    }
    let mut mixed = request.clone();
    mixed["work_limit"] = json!("5000000");
    mixed["source"] = json!(INBOX.replacen("init {", "init { policy != VolatileDedup and", 1));
    let mixed = add(mixed);
    let rows = mixed["report"]["rows"].as_array().unwrap();
    assert_eq!(rows[0]["check"]["result"]["verdict"], "holds");
    assert_eq!(rows[1]["check"]["status"], "error");
    assert_eq!(rows[1]["check"]["diagnostic"]["kind"], "no_initial_state");
    assert_eq!(rows[2]["check"]["result"]["verdict"], "holds");

    let mut too_many = request;
    too_many["filters"] = json!({"scenarios":[],"properties":[]});
    let capped = add(too_many);
    assert_eq!(capped["ok"], false);
    assert!(
        capped["error"]["message"]
            .as_str()
            .unwrap()
            .contains("1 to 8")
    );
    serde_json::to_writer(std::io::stdout().lock(), &cases).unwrap();
}

#[cfg(not(feature = "shared-safety-study"))]
fn main() {
    panic!("this fixture generator requires the shared-safety-study feature");
}
