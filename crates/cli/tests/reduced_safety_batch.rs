#![cfg(feature = "behavioral-reduction-study")]

#[path = "reduced_safety_batch/bindings.rs"]
mod bindings;

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use model_workbench_protocol::reduced_safety_batch::{Envelope, schema};
use serde_json::{Value, json};

const SOURCE: &str = r"
model Delivery {
    enum Peer { A, B, C }
    const enabled: Bool
    fact Legal = enabled
    var ready: Bool
    var ignored: Bool
    var peer: Peer
    init { not ready and not ignored }
    action mark(p: Peer) when enabled {
        ready := true
        peer := p
    }
    action toggleIgnored() when true { ignored := not ignored }
    invariant BooleanReady = ready or not ready
    invariant NeverReady = not ready
    invariant BooleanIgnored = ignored or not ignored
    invariant NamedPeer = peer == peer
    predicate Ready = ready
    predicate Configured = enabled
    temporal EventuallyReady = always(not ready implies eventually(ready))
    scenario S { bind enabled = true }
    scenario Free {}
    scenario Blocked { bind enabled = false }
    check BooleanReady in S expect holds
    check NeverReady in S expect violation
    check BooleanIgnored in S expect holds
    find reachable Ready in S expect found
    check EventuallyReady in S expect violation
    find instance Configured in S expect found
    check NamedPeer in S expect holds
    check BooleanReady in Free
    check BooleanReady in Blocked
}
";

fn run(model: &Path, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(model)
        .args(options)
        .output()
        .unwrap()
}

fn batch(model: &Path, extra: &[&str]) -> (i32, Value) {
    let output = run(
        model,
        &[&["--all", "--reduce-safety", "--json"], extra].concat(),
    );
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"));
    let schema = serde_json::to_value(schema()).unwrap();
    jsonschema::draft202012::new(&schema)
        .unwrap()
        .validate(&report)
        .unwrap();
    Envelope::decode(&output.stdout).unwrap();
    (output.status.code().unwrap(), report)
}

#[test]
fn mixed_batch_retains_each_single_verdict_decline_and_trace() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("delivery.model");
    fs::write(&model, SOURCE).unwrap();
    let traces = dir.path().join("traces");

    let (status, report) = batch(&model, &["--trace-dir", traces.to_str().unwrap()]);
    assert_eq!(status, 2);
    assert_eq!(
        report["totals"],
        json!({
            "queries":"9", "completed":"5", "passed":"4", "failed":"0", "cutoffs":"0",
            "diagnostics":"4", "no_admissible_configuration":"1"
        })
    );
    let rows = report["rows"].as_array().unwrap();
    for (index, row) in rows.iter().enumerate() {
        let scenario = row["query"]["scenario"].as_str().unwrap();
        let property = row["query"]["property"].as_str().unwrap();
        let path = dir.path().join(format!("single-{index}.trace.json"));
        let singles = run(
            &model,
            &[
                "--scenario",
                scenario,
                "--property",
                property,
                "--reduce-safety",
                "--json",
                "--trace",
                path.to_str().unwrap(),
            ],
        );
        let single: Value = serde_json::from_slice(&singles.stdout).unwrap();
        assert_eq!(row["check"], single["check"], "{scenario}/{property}");
        assert_eq!(row["trace"], single["trace"], "{scenario}/{property}");
        if index == 1 {
            assert_eq!(row["check"]["result"]["verdict"]["replayed_steps"], "1");
            let batch_trace = traces.join("S-NeverReady.trace.json");
            assert_eq!(fs::read(&batch_trace).unwrap(), fs::read(path).unwrap());
            let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("replay")
                .arg(&model)
                .arg(batch_trace)
                .output()
                .unwrap();
            assert!(replay.status.success(), "{replay:?}");
        }
    }
    let ordinary = run(&model, &["--all", "--json"]);
    let labeled: Value = serde_json::from_slice(&ordinary.stdout).unwrap();
    for index in [0, 1, 2, 6] {
        assert_eq!(
            rows[index]["check"]["result"]["verdict"]["kind"],
            labeled["rows"][index]["result"]["verdict"],
        );
    }
}

#[test]
fn filtered_cuts_and_class_selection_keep_their_query_identity() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("delivery.model");
    fs::write(&model, SOURCE).unwrap();
    let (status, report) = batch(
        &model,
        &[
            "--scenario",
            "S",
            "--property",
            "NeverReady",
            "--property",
            "BooleanReady",
            "--work-limit",
            "0",
        ],
    );
    assert_eq!(status, 3);
    assert_eq!(report["totals"]["cutoffs"], "2");
    assert_eq!(report["totals"]["completed"], "0");
    assert_eq!(report["rows"][0]["query"]["property"], "BooleanReady");

    let (status, report) = batch(
        &model,
        &[
            "--scenario",
            "S",
            "--property",
            "NamedPeer",
            "--symmetry-class",
            "Peer=A,B,C",
        ],
    );
    assert_eq!(status, 0, "{report:?}");
    assert_eq!(report["totals"]["passed"], "1");
    assert_eq!(report["rows"][0]["query"]["property"], "NamedPeer");
    assert_eq!(report["rows"][0]["check"]["result"]["representatives"], "1");

    let (status, unstarted) = batch(&model, &["--scenario", "Unknown"]);
    assert_eq!(status, 2);
    assert!(unstarted["diagnostic"].is_object());
    assert_eq!(unstarted["rows"], json!([]));
}

#[cfg(feature = "shared-safety-study")]
#[test]
fn shared_batch_preserves_independent_results_at_multiple_work_limits() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("delivery.model");
    fs::write(&model, SOURCE).unwrap();
    let doc = model_workbench::prepare(SOURCE).unwrap();
    let properties = ["BooleanReady", "NeverReady", "BooleanIgnored"];
    let exact =
        model_workbench::check_reduced_safety(&doc, "S", "NeverReady", &[], 5_000_000, true)
            .unwrap()
            .projection
            .stats
            .work;
    for limit in [exact - 1, exact] {
        let group =
            model_workbench::try_check_shared_reduced_safety(&doc, "S", &properties, limit, true)
                .expect("fixed state invariants enter projected sharing");
        assert_eq!(group.rows.len(), properties.len());
        assert!(
            group
                .traversals
                .iter()
                .any(|traversal| traversal.requests == [0, 1])
        );
        let path = group.rows.into_iter().nth(1).unwrap().unwrap();
        let ordinary =
            model_workbench::check_reduced_safety(&doc, "S", "NeverReady", &[], limit, true)
                .unwrap();
        assert_eq!(path.projection.outcome, ordinary.projection.outcome);
        assert_eq!(path.projection.stats, ordinary.projection.stats);
        assert_eq!(path.trace, ordinary.trace);
    }
    assert!(
        model_workbench::try_check_shared_reduced_safety(
            &doc,
            "S",
            &["BooleanReady", "EventuallyReady"],
            exact,
            true,
        )
        .is_none()
    );
    assert!(
        model_workbench::try_check_shared_reduced_safety(
            &doc,
            "Free",
            &["BooleanReady"],
            exact,
            true,
        )
        .is_none()
    );

    for limit in ["0", "40", "70", "100", "5000000"] {
        let isolated_dir = dir.path().join(format!("isolated-{limit}"));
        let shared_dir = dir.path().join(format!("shared-{limit}"));
        let (sequential_status, sequential) = batch(
            &model,
            &[
                "--work-limit",
                limit,
                "--trace-dir",
                isolated_dir.to_str().unwrap(),
            ],
        );
        let (shared_status, shared) = batch(
            &model,
            &[
                "--work-limit",
                limit,
                "--trace-dir",
                shared_dir.to_str().unwrap(),
                "--share-safety",
                "--jobs",
                "1",
            ],
        );
        assert_eq!(shared_status, sequential_status, "work {limit}");
        assert_eq!(shared["rows"], sequential["rows"], "work {limit}");
        assert_eq!(shared["totals"], sequential["totals"], "work {limit}");
    }

    let invalid = run(
        &model,
        &[
            "--all",
            "--reduce-safety",
            "--share-safety",
            "--symmetry-class",
            "Peer=A,B",
        ],
    );
    assert_eq!(invalid.status.code(), Some(2));
    assert!(
        String::from_utf8(invalid.stderr)
            .unwrap()
            .contains("--share-safety with symmetry classes")
    );
}

#[test]
#[cfg(unix)]
fn a_trace_collision_keeps_the_violation_and_protects_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("delivery.model");
    fs::write(&model, SOURCE).unwrap();
    let trace = dir.path().join("S-NeverReady.trace.json");
    fs::hard_link(&model, &trace).unwrap();
    let (status, report) = batch(
        &model,
        &[
            "--scenario",
            "S",
            "--property",
            "NeverReady",
            "--trace-dir",
            dir.path().to_str().unwrap(),
        ],
    );
    assert_eq!(status, 2);
    assert_eq!(report["totals"]["passed"], "1");
    assert_eq!(
        report["rows"][0]["check"]["result"]["verdict"]["kind"],
        "violation"
    );
    assert_eq!(report["rows"][0]["trace"]["status"], "failed");
    assert_eq!(fs::read_to_string(&model).unwrap(), SOURCE);
    assert_eq!(fs::read_to_string(trace).unwrap(), SOURCE);
}

#[test]
fn independent_workers_preserve_order_limits_and_published_trace() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("delivery.model");
    fs::write(&model, SOURCE).unwrap();

    for limit in ["0", "100000"] {
        let serial_traces = dir.path().join(format!("serial-{limit}"));
        let options = ["--all", "--reduce-safety", "--json", "--work-limit", limit];
        let serial = run(
            &model,
            &[
                &options[..],
                &["--trace-dir", serial_traces.to_str().unwrap()],
            ]
            .concat(),
        );
        let serial_report = Envelope::decode(&serial.stdout).unwrap();
        assert_eq!(serial_report.rows.len(), 9);
        let serial_witness = serial_traces.join("S-NeverReady.trace.json");
        if limit == "0" {
            assert!(!serial_witness.exists());
        } else {
            assert!(serial_witness.is_file());
        }

        for jobs in ["1", "2", "4"] {
            let traces = dir.path().join(format!("jobs-{jobs}-{limit}"));
            let worker = run(
                &model,
                &[
                    &options[..],
                    &["--jobs", jobs, "--trace-dir", traces.to_str().unwrap()],
                ]
                .concat(),
            );
            assert_eq!(worker.status, serial.status, "{worker:?}");
            assert_eq!(worker.stdout, serial.stdout, "jobs={jobs}, limit={limit}");
            let witness = traces.join("S-NeverReady.trace.json");
            assert_eq!(witness.exists(), serial_witness.exists());
            if witness.exists() {
                assert_eq!(
                    fs::read(&witness).unwrap(),
                    fs::read(&serial_witness).unwrap()
                );
            }
        }
    }
}

#[cfg(feature = "shared-safety-study")]
#[test]
fn reduced_shared_workers_match_streamed_reports_across_group_boundaries() {
    use std::{collections::BTreeMap, fmt::Write as _};

    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("delivery.model");
    let mut source = SOURCE.trim_end().strip_suffix('}').unwrap().to_owned();
    source.push_str("scenario Alt extends S {}\n");
    source.push_str("action invariant SameReady = ready == ready'\n");
    source.push_str("check SameReady in S expect violation\n");
    for i in 0..12 {
        writeln!(source, "invariant Extra{i} = ready or not ready").unwrap();
        writeln!(source, "check Extra{i} in S expect holds").unwrap();
    }
    source.push_str("check BooleanIgnored in Free\ncheck Extra0 in Free\n");
    source.push_str("check BooleanReady in Alt expect holds\n");
    source.push_str("check NeverReady in Alt expect violation\n}");
    fs::write(&model, &source).unwrap();

    let document = model_workbench::prepare(&source).unwrap();
    let exact =
        model_workbench::check_reduced_safety(&document, "S", "NeverReady", &[], 100_000, true)
            .unwrap()
            .projection
            .stats
            .work;
    let snapshot = |path: &Path| {
        fs::read_dir(path)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<BTreeMap<_, _>>()
    };

    for limit in [0, exact - 1, exact, 100_000] {
        let limit = limit.to_string();
        let options = [
            "--all",
            "--reduce-safety",
            "--share-safety",
            "--json",
            "--work-limit",
            &limit,
        ];
        let serial_dir = dir.path().join(format!("serial-{limit}"));
        let serial = run(
            &model,
            &[&options[..], &["--trace-dir", serial_dir.to_str().unwrap()]].concat(),
        );
        let serial_report = Envelope::decode(&serial.stdout).unwrap();
        assert_eq!(serial_report.rows.len(), 26);
        let expected_traces = snapshot(&serial_dir);
        if limit == "100000" {
            assert!(expected_traces.contains_key(std::ffi::OsStr::new("S-NeverReady.trace.json")));
            assert!(
                expected_traces.contains_key(std::ffi::OsStr::new("Alt-NeverReady.trace.json"))
            );
        }
        for jobs in ["2", "4"] {
            let traces = dir.path().join(format!("shared-{limit}-{jobs}"));
            let parallel = run(
                &model,
                &[
                    &options[..],
                    &["--jobs", jobs, "--trace-dir", traces.to_str().unwrap()],
                ]
                .concat(),
            );
            assert_eq!(parallel.status, serial.status, "{parallel:?}");
            assert_eq!(parallel.stdout, serial.stdout, "jobs {jobs}, work {limit}");
            assert_eq!(snapshot(&traces), expected_traces);
        }
    }
}

#[test]
fn explicit_dependency_caps_preserve_order_and_per_query_budgets() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("delivery.model");
    fs::write(&model, SOURCE).unwrap();
    let selection = [
        "--scenario",
        "S",
        "--property",
        "BooleanReady",
        "--property",
        "NeverReady",
        "--property",
        "BooleanIgnored",
    ];
    let (code, legacy) = batch(&model, &selection);
    assert_eq!(code, 0);
    assert!(legacy["request"].get("analysis_work_limit").is_none());

    let run_cap = |cap, extra: &[&str]| {
        batch(
            &model,
            &[&selection[..], &["--analysis-work-limit", cap], extra].concat(),
        )
    };
    let (code, raised) = run_cap("131072", &[]);
    assert_eq!(code, 0);
    assert_eq!(raised["request"]["analysis_work_limit"], "131072");
    assert_eq!(raised["rows"], legacy["rows"]);

    let (code, stopped) = run_cap("0", &[]);
    assert_eq!(code, 3);
    for row in stopped["rows"].as_array().unwrap() {
        assert_eq!(
            row["check"]["result"]["verdict"],
            json!({"kind":"cutoff","reason":"dependency_analysis"})
        );
        assert_eq!(row["check"]["result"]["representatives"], "0");
    }
    assert_eq!(stopped["totals"]["cutoffs"], "3");
    let (code, workers) = run_cap("0", &["--jobs", "4"]);
    assert_eq!(code, 3);
    assert_eq!(workers, stopped);

    if cfg!(feature = "shared-safety-study") {
        for (cap, expected) in [("131072", &raised), ("0", &stopped)] {
            let (code, shared) = run_cap(cap, &["--share-safety", "--jobs", "4"]);
            assert_eq!(code, if cap == "0" { 3 } else { 0 });
            assert_eq!(shared["rows"], expected["rows"]);
            assert_eq!(shared["totals"], expected["totals"]);
        }
    }
    let mut invalid = raised;
    invalid["request"]["analysis_work_limit"] = json!("1");
    assert!(Envelope::decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
}

#[path = "reduced_safety_batch/cache.rs"]
mod cache;
