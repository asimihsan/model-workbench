use super::*;

#[test]
fn indexed_batch_workers_match_independent_activation_and_replay() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("index.model");
    let source = include_str!("../../../../examples/authorization-scale/index_cache_control.model")
        .replace(
            "  scenario Queued",
            r#"  invariant NeverDelivered = observer == observer and not delivered
  check NeverDelivered in Queued expect violation
  temporal Progress = always(not delivered implies eventually(delivered))
  check Progress in Queued expect holds
  scenario Queued"#,
        );
    fs::write(&model, &source).unwrap();
    let classes = ["--symmetry-class", "Peer=First,Second"];
    let policy = ["--binding-strategy", "membership"];
    let batch_check = |workers: &str, budget: &str, traces: &Path| {
        batch(
            &model,
            &[
                classes.as_slice(),
                &policy,
                &[
                    "--jobs",
                    workers,
                    "--work-limit",
                    budget,
                    "--trace-dir",
                    traces.to_str().unwrap(),
                ],
            ]
            .concat(),
        )
    };
    let high = "100000";
    let traces = dir.path().join("parallel");
    let (status, parallel) = batch_check("4", high, &traces);
    assert_eq!(status, 2, "the temporal row must decline separately");
    assert_eq!(parallel["request"]["binding_strategy"], "membership");
    assert_eq!(parallel["rows"][0]["query"]["property"], "NeverDelivered");
    assert_eq!(parallel["rows"][1]["query"]["property"], "Progress");
    assert_eq!(
        parallel["rows"][2]["query"]["property"],
        "DeliveryRequiresTicket"
    );
    assert_eq!(parallel["rows"][1]["check"]["status"], "error");
    assert!(parallel["rows"][1].get("binding_execution").is_none());
    assert_eq!(
        parallel["rows"][0]["check"]["result"]["verdict"]["kind"],
        "violation"
    );
    assert_eq!(
        parallel["rows"][2]["check"]["result"]["verdict"]["kind"],
        "holds"
    );
    assert_eq!(
        parallel["rows"][2]["binding_execution"]["planned_actions"]["membership"],
        "2"
    );
    let (serial_status, serial) = batch_check("1", high, &dir.path().join("serial"));
    assert_eq!(serial_status, status);
    assert_eq!(serial, parallel);
    let expected_trace = fs::read(traces.join("Queued-NeverDelivered.trace.json")).unwrap();
    let document = model_workbench::prepare(&source).unwrap();
    let replay = model_workbench::replay(&document, &expected_trace, None).unwrap();
    assert_eq!(replay.witness.steps.len(), 1);
    assert_eq!(replay.witness.steps[0].action, "deliver");

    let completion_work = parallel["rows"][0]["check"]["result"]["work"]["used"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    for (budget, verdict, save_trace) in [
        (completion_work, "violation", true),
        (completion_work - 1, "cutoff", false),
    ] {
        let traces = dir.path().join(format!("limit-{budget}"));
        let work = budget.to_string();
        let (status, current) = batch_check("4", &work, &traces);
        assert_eq!(status, 2);
        let violating = &current["rows"][0];
        assert_eq!(violating["check"]["result"]["verdict"]["kind"], verdict);
        assert!(violating.get("binding_execution").is_some());
        let trace = traces.join("Queued-NeverDelivered.trace.json");
        assert_eq!(trace.exists(), save_trace);
        if save_trace {
            assert_eq!(fs::read(trace).unwrap(), expected_trace);
        } else {
            assert_eq!(violating["check"]["result"]["verdict"]["reason"], "replay");
        }
        for row in current["rows"].as_array().unwrap() {
            let property = row["query"]["property"].as_str().unwrap();
            let single_trace = dir.path().join(format!("{property}-{budget}.json"));
            let single = run(
                &model,
                &[
                    classes.as_slice(),
                    &policy,
                    &[
                        "--reduce-safety",
                        "--scenario",
                        "Queued",
                        "--property",
                        property,
                        "--work-limit",
                        &work,
                        "--trace",
                        single_trace.to_str().unwrap(),
                        "--json",
                    ],
                ]
                .concat(),
            );
            let checked: Value = serde_json::from_slice(&single.stdout).unwrap();
            for field in ["check", "binding_execution", "trace"] {
                assert_eq!(row.get(field), checked.get(field), "{property}/{field}");
            }
        }
    }

    let short = (completion_work - 1).to_string();
    let (status, isolated) = batch(
        &model,
        &[
            classes.as_slice(),
            &policy,
            &["--property", "NeverDelivered", "--work-limit", &short],
        ]
        .concat(),
    );
    assert_eq!(status, 3);
    assert_eq!(isolated["totals"]["cutoffs"], "1");
    assert_eq!(isolated["totals"]["diagnostics"], "0");

    let incompatible = run(
        &model,
        &[
            "--all",
            "--reduce-safety",
            "--share-safety",
            "--symmetry-class",
            "Peer=First,Second",
            "--binding-strategy",
            "membership",
        ],
    );
    assert_eq!(incompatible.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&incompatible.stderr).contains("--share-safety"));
}
