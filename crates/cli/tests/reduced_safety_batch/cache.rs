use super::*;
use model_workbench_protocol::reduced_safety::Report;

const INDEXED: &[&str] = &[
    "--symmetry-class",
    "Peer=First,Second",
    "--binding-strategy",
    "membership",
];

#[test]
fn bounded_cache_preserves_indexed_batch_evidence_and_replay() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("index.model");
    let source = include_str!("../../../../examples/authorization-scale/index_cache_control.model")
        .replace(
            "  scenario Queued",
            r#"  invariant NeverDelivered = observer == observer and not delivered
  check NeverDelivered in Queued expect violation
  scenario Queued"#,
        );
    fs::write(&model, &source).unwrap();

    let (status, uncached) = batch(
        &model,
        &[
            INDEXED,
            &["--trace-dir", directory.path().to_str().unwrap()],
        ]
        .concat(),
    );
    assert_eq!(status, 0);
    let trace_path = directory.path().join("Queued-NeverDelivered.trace.json");
    let expected_trace = fs::read(&trace_path).unwrap();
    let prepared = model_workbench::prepare(&source).unwrap();
    let replay = model_workbench::replay(&prepared, &expected_trace, None).unwrap();
    assert_eq!(replay.witness.steps[0].action, "deliver");

    for limits in ["0,0", "16,0", "16,100"] {
        let options = [INDEXED, &["--empty-cache-limits", limits]].concat();
        let with_workers = |jobs| batch(&model, &[options.as_slice(), &["--jobs", jobs]].concat());
        let (status, parallel) = with_workers("4");
        assert_eq!(status, 0);
        assert_eq!(with_workers("1"), (status, parallel.clone()));
        let implicit = [&INDEXED[..2], &["--empty-cache-limits", limits]].concat();
        assert_eq!(batch(&model, &implicit), (status, parallel.clone()));
        Envelope::decode(&serde_json::to_vec(&parallel).unwrap()).unwrap();
        for (baseline, optimized) in uncached["rows"]
            .as_array()
            .unwrap()
            .iter()
            .zip(parallel["rows"].as_array().unwrap())
        {
            for key in ["query", "check"] {
                assert_eq!(baseline[key], optimized[key], "{limits}: {key}");
            }
            let before = &baseline["binding_execution"];
            let after = &optimized["binding_execution"];
            for key in ["planned_actions", "candidates", "prefix_rejections"] {
                assert_eq!(before[key], after[key], "{limits}: {key}");
            }
            let started = |row: &Value| {
                row["started_groups"]
                    .as_object()
                    .unwrap()
                    .values()
                    .map(count)
                    .sum::<u64>()
            };
            assert_eq!(
                started(before),
                started(after) + count(&optimized["empty_cache_execution"]["hits"]),
                "{limits}: cache hits bypass physical binding generation",
            );
        }
        let cache = &parallel["rows"][1]["empty_cache_execution"];
        assert_eq!(cache["status"], "ready");
        assert_eq!(cache["hits"], if limits == "16,100" { "1" } else { "0" });
        if limits != "16,100" {
            assert_eq!(cache["retained_keys"], "0");
        }
        assert_eq!(parallel["rows"][0]["empty_cache_execution"]["hits"], "0");
        let mut malformed = parallel.clone();
        malformed["rows"][1]["empty_cache_execution"]["retained_keys"] = json!("17");
        assert!(Envelope::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
        let mut malformed = parallel.clone();
        malformed["rows"][1]["empty_cache_execution"]["hits"] = json!("18446744073709551615");
        assert!(Envelope::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
        let mut malformed = parallel.clone();
        malformed["rows"][1]["empty_cache_execution"]["eligible_actions"] = json!("3");
        assert!(Envelope::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
        if limits == "0,0" {
            let mut malformed = parallel.clone();
            malformed["rows"][1]["empty_cache_execution"]["retention_limited_groups"] = json!("1");
            assert!(Envelope::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
        }
        let mut malformed = parallel;
        malformed["rows"][1]
            .as_object_mut()
            .unwrap()
            .remove("empty_cache_execution");
        assert!(Envelope::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
    }

    let completion = uncached["rows"][0]["check"]["result"]["work"]["used"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    for budget in [0, completion - 1, completion] {
        let work = budget.to_string();
        let trace = directory.path().join(format!("cached-{budget}.trace.json"));
        let result = run(
            &model,
            &[
                INDEXED,
                &[
                    "--reduce-safety",
                    "--scenario",
                    "Queued",
                    "--property",
                    "NeverDelivered",
                    "--empty-cache-limits",
                    "16,100",
                    "--work-limit",
                    &work,
                    "--trace",
                    trace.to_str().unwrap(),
                    "--json",
                ],
            ]
            .concat(),
        );
        Report::decode(&result.stdout).unwrap();
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        if budget < completion {
            assert_eq!(result.status.code(), Some(3));
            assert!(!trace.exists());
            if budget == 0 {
                assert_eq!(report["empty_cache_execution"]["status"], "not_planned");
            } else {
                assert_eq!(report["check"]["result"]["verdict"]["reason"], "replay");
            }
        } else {
            assert_eq!(result.status.code(), Some(0));
            assert_eq!(fs::read(trace).unwrap(), expected_trace);
        }
    }
}

fn count(value: &Value) -> u64 {
    value.as_str().unwrap().parse().unwrap()
}

#[test]
fn empty_cache_rejects_missing_indexing_and_excessive_retention() {
    let model = Path::new("unused.model");
    for (options, diagnostic) in [
        (
            &[
                "--reduce-safety",
                "--symmetry-class",
                "Peer=First,Second",
                "--binding-strategy",
                "enumerate",
                "--empty-cache-limits",
                "16,0",
            ][..],
            "requires --binding-strategy membership",
        ),
        (
            &["--empty-cache-limits", "16,0"][..],
            "requires --binding-strategy membership",
        ),
        (
            &["--empty-cache-limits", "16385,0"][..],
            "within the cache bounds",
        ),
        (
            &["--empty-cache-limits", "16,1048577"][..],
            "within the cache bounds",
        ),
    ] {
        let output = run(model, options);
        assert_eq!(output.status.code(), Some(2));
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains(diagnostic)
        );
    }
}
