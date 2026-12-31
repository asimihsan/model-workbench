#![cfg(feature = "behavioral-reduction-study")]

#[path = "reduced_safety/bindings.rs"]
mod bindings;

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn model() -> String {
    [
        ("@@USERS@@", "U0, U1, U2"),
        ("@@WORKSPACES@@", "space0, space1"),
        ("@@CHANNELS@@", "channel0, channel1, channel2"),
        ("@@EXTRA_ROLES@@", ", Role2"),
        (
            "@@HOME@@",
            "channel0: space0, channel1: space1, channel2: space0",
        ),
        ("@@CROSS_VERDICT@@", "violation"),
    ]
    .into_iter()
    .fold(
        include_str!("../../../examples/authorization-scale/workspace.model.in").to_owned(),
        |source, (marker, value)| source.replace(marker, value),
    )
}

fn check(source: &Path, scenario: &str, property: &str, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(source)
        .args([
            "--scenario",
            scenario,
            "--property",
            property,
            "--reduce-safety",
        ])
        .args(flags)
        .output()
        .unwrap()
}

#[test]
fn reduced_authorization_is_decisive_only_with_complete_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("access.model");
    let model = model();
    fs::write(&source, &model).unwrap();
    let held = check(
        &source,
        "Repaired",
        "AuthorizationSafe",
        &[
            "--symmetry-class",
            "Role=Viewer,Role2",
            "--work-limit",
            "50000000",
        ],
    );
    assert!(held.status.success(), "{held:?}");
    let text = String::from_utf8(held.stdout).unwrap();
    assert!(text.contains("AuthorizationSafe in Repaired: holds"));
    assert!(text.contains("Representatives: 1573. Generated named edges: 6862."));
    assert!(text.contains("Expected holds (met)."));

    let cutoff = check(
        &source,
        "Repaired",
        "AuthorizationSafe",
        &["--symmetry-class", "Role=Viewer,Role2", "--work-limit", "0"],
    );
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    assert!(
        String::from_utf8(cutoff.stdout)
            .unwrap()
            .contains("Expected holds (unresolved).")
    );

    let dependency_cutoff = check(
        &source,
        "Repaired",
        "AuthorizationSafe",
        &["--analysis-work-limit", "0"],
    );
    assert_eq!(
        dependency_cutoff.status.code(),
        Some(3),
        "{dependency_cutoff:?}"
    );
    assert!(
        String::from_utf8(dependency_cutoff.stdout)
            .unwrap()
            .contains("Stopped at dependency analysis limit.")
    );

    let json_cutoff = check(
        &source,
        "Repaired",
        "AuthorizationSafe",
        &["--analysis-work-limit", "0", "--json"],
    );
    assert_eq!(json_cutoff.status.code(), Some(3), "{json_cutoff:?}");
    use model_workbench_protocol::reduced_safety::Report;
    Report::decode(&json_cutoff.stdout).unwrap();
    let mut inconsistent: serde_json::Value = serde_json::from_slice(&json_cutoff.stdout).unwrap();
    inconsistent["request"]["analysis_work_limit"] =
        inconsistent["check"]["result"]["work"]["used"].clone();
    assert!(Report::decode(&serde_json::to_vec(&inconsistent).unwrap()).is_err());

    let class_cutoff = check(
        &source,
        "Repaired",
        "AuthorizationSafe",
        &[
            "--symmetry-class",
            "Role=Viewer,Role2",
            "--analysis-work-limit",
            "0",
            "--json",
        ],
    );
    assert_eq!(class_cutoff.status.code(), Some(3), "{class_cutoff:?}");
    let class_report: serde_json::Value = serde_json::from_slice(&class_cutoff.stdout).unwrap();
    Report::decode(&class_cutoff.stdout).unwrap();
    assert_eq!(
        class_report["check"]["result"]["verdict"]["reason"],
        "dependency_analysis"
    );

    let json_completed = check(
        &source,
        "JointPromotion",
        "NoUnexpectedAdmin",
        &["--analysis-work-limit", "131072", "--json"],
    );
    assert!(json_completed.status.success(), "{json_completed:?}");
    Report::decode(&json_completed.stdout).unwrap();
    let mut inconsistent: serde_json::Value =
        serde_json::from_slice(&json_completed.stdout).unwrap();
    inconsistent["request"]["analysis_work_limit"] = serde_json::json!("1");
    assert!(Report::decode(&serde_json::to_vec(&inconsistent).unwrap()).is_err());

    for (scenario, property, expected) in [
        (
            "JointPromotion",
            "NoUnexpectedAdmin",
            &["issue", "accept", "delegate", "review", "promote"][..],
        ),
        (
            "CrossWorkspace",
            "AccessIsLocal",
            &["issue", "accept", "grantOrdinary"][..],
        ),
    ] {
        let path = directory.path().join(format!("{scenario}.trace.json"));
        let output = check(
            &source,
            scenario,
            property,
            &[
                "--work-limit",
                "50000000",
                "--analysis-work-limit",
                "131072",
                "--trace",
                path.to_str().unwrap(),
            ],
        );
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains("Expected violation (met).")
        );
        let replay = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("replay")
            .arg(&source)
            .arg(&path)
            .output()
            .unwrap();
        assert!(replay.status.success(), "{replay:?}");
        let bytes = fs::read(&path).unwrap();
        let document = model_workbench::prepare(&model).unwrap();
        let replayed = model_workbench::replay(&document, &bytes, None).unwrap();
        assert_eq!(
            replayed
                .witness
                .steps
                .iter()
                .map(|step| step.action.as_str())
                .collect::<Vec<_>>(),
            expected
        );

        let cutoff = check(
            &source,
            scenario,
            property,
            &[
                "--work-limit",
                "0",
                "--trace",
                path.to_str().unwrap(),
                "--replace-trace",
            ],
        );
        assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
        assert!(
            String::from_utf8(cutoff.stdout)
                .unwrap()
                .contains("Stopped at resource limit during planning.")
        );
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn reduced_check_rejects_incompatible_options_and_protects_model_replacement() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("access.model");
    let model = model();
    fs::write(&source, &model).unwrap();
    for flags in [
        &["--json-v1"][..],
        &["--json-v2"],
        &["--solver", "exhaustive"],
        &["--symmetry-class", "Role=Viewer,"],
        &["--trace", source.to_str().unwrap(), "--replace-trace"],
    ] {
        let output = check(&source, "JointPromotion", "NoUnexpectedAdmin", flags);
        assert_eq!(output.status.code(), Some(2), "{flags:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
    }
    assert_eq!(fs::read_to_string(source).unwrap(), model);
}

#[test]
fn replay_cutoff_can_charge_zero_replay_work_for_an_initial_violation() {
    use model_workbench_protocol::reduced_safety::{Check, Cutoff, Report, Verdict};

    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("initial.model");
    fs::write(
        &source,
        "model Initial {
            var active: Bool
            init { not active }
            action start() when not active { active := true }
            invariant Active = active
            scenario S {}
            check Active in S expect violation
        }",
    )
    .unwrap();
    let run = |limit: &str, status| {
        let output = check(&source, "S", "Active", &["--json", "--work-limit", limit]);
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let report = Report::decode(&output.stdout).unwrap();
        let Check::Checked { result } = report.check else {
            panic!("expected a checked result: {report:?}");
        };
        result
    };
    let completed = run("100000", 0);
    assert!(matches!(completed.verdict, Verdict::Violation { .. }));
    let before_replay = completed.work.used.0 - completed.work.replay.0;
    let cutoff = run(&before_replay.to_string(), 3);
    assert_eq!(
        cutoff.verdict,
        Verdict::Cutoff {
            reason: Cutoff::Replay
        }
    );
    assert_eq!(
        (
            cutoff.representatives.0,
            cutoff.generated_named_edges.0,
            cutoff.work.replay.0
        ),
        (1, 0, 0)
    );
}

#[test]
fn reduced_json_keeps_verdict_work_and_trace_publication_separate() {
    use model_workbench_protocol::reduced_safety::{Report, schema};
    use serde_json::{Value, json};

    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("access.model");
    fs::write(&source, model()).unwrap();
    let trace = directory.path().join("joint.trace.json");
    let validator = jsonschema::draft202012::new(&serde_json::to_value(schema()).unwrap()).unwrap();
    let read = |output: Output, status| {
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        Report::decode(&output.stdout).unwrap();
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        validator.validate(&report).unwrap();
        report
    };
    let run = |extra: &[&str]| check(&source, "JointPromotion", "NoUnexpectedAdmin", extra);
    let trace_path = trace.to_str().unwrap();
    let saved = read(
        run(&["--json", "--work-limit", "50000000", "--trace", trace_path]),
        0,
    );
    let original_trace = fs::read(&trace).unwrap();
    assert_eq!(saved["schema"], "model-workbench/reduced-safety-check/v1");
    assert_eq!(
        saved["check"]["result"]["verdict"],
        json!({"kind":"violation","replayed_steps":"5"})
    );
    assert_eq!(saved["trace"]["status"], "saved");
    assert_eq!(saved["check"]["result"]["judgement"], "met");

    let collision = read(
        run(&["--json", "--work-limit", "50000000", "--trace", trace_path]),
        2,
    );
    assert_eq!(collision["check"], saved["check"]);
    assert_eq!(collision["trace"]["status"], "failed");
    assert_eq!(fs::read(&trace).unwrap(), original_trace);

    let cutoff = read(
        run(&[
            "--json",
            "--work-limit",
            "0",
            "--trace",
            trace_path,
            "--replace-trace",
        ]),
        3,
    );
    assert_eq!(
        cutoff["check"]["result"]["verdict"],
        json!({"kind":"cutoff","reason":"planning"})
    );
    assert_eq!(cutoff["check"]["result"]["judgement"], "unresolved");
    assert_eq!(cutoff["trace"]["status"], "unavailable");
    assert_eq!(fs::read(&trace).unwrap(), original_trace);

    let unsupported = read(check(&source, "Repaired", "Unknown", &["--json"]), 2);
    assert_eq!(unsupported["check"]["status"], "error");
    assert!(unsupported["source_sha256"].is_string());
}

#[test]
fn a_later_malformed_class_survives_a_cutoff_before_its_validation() {
    use model_workbench_protocol::reduced_safety::{Check, Cutoff, Report, Verdict};
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("access.model");
    fs::write(&source, model()).unwrap();
    // Planning charges one unit for each member of the first class.
    for (limit, status) in [("1", 3), ("2", 2)] {
        let output = check(
            &source,
            "Repaired",
            "AuthorizationSafe",
            &[
                "--json",
                "--symmetry-class",
                "Role=Viewer,Role2",
                "--symmetry-class",
                "User=U1,U1",
                "--work-limit",
                limit,
            ],
        );
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let report = Report::decode(&output.stdout).unwrap();
        assert_eq!(report.request.classes[1].members, ["U1", "U1"]);
        match report.check {
            Check::Checked { result } => {
                assert_eq!(status, 3);
                assert_eq!(
                    result.verdict,
                    Verdict::Cutoff {
                        reason: Cutoff::Planning
                    }
                );
            }
            Check::Error { diagnostic } => {
                assert_eq!(status, 2);
                assert!(diagnostic.message.contains("distinct variants"));
            }
        }
    }
}

#[test]
fn durable_inbox_preserves_both_guarantees_across_every_crash_policy() {
    // Complete the two-by-four matrix without changing the tutorial's queries.
    let original = include_str!("../../../examples/durable-inbox/durable_inbox.model");
    let model = format!(
        "{}\n check AtMostOnce in LostEffect\n check AckedEffect in Split\n check AckedEffect in Forgotten\n}}",
        original.trim_end().strip_suffix('}').unwrap()
    );
    let document = model_workbench::prepare(&model).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("inbox.model");
    fs::write(&source, &model).unwrap();

    for scenario in ["Safe", "Split", "Forgotten", "LostEffect"] {
        for property in ["AtMostOnce", "AckedEffect"] {
            let expected: &[&str] = match (scenario, property) {
                ("Split", "AtMostOnce") => &["submit", "apply", "crash", "recover", "apply"],
                ("Forgotten", "AtMostOnce") => &["submit", "commit", "crash", "recover", "commit"],
                ("LostEffect", "AckedEffect") => &["submit", "commit", "ack", "crash"],
                _ => &[],
            };
            for reduced in [false, true] {
                let trace = directory
                    .path()
                    .join(format!("{scenario}-{property}-{reduced}.json"));
                let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
                command.arg("check").arg(&source).args([
                    "--scenario",
                    scenario,
                    "--property",
                    property,
                    "--json",
                    "--work-limit",
                    "10000000",
                ]);
                if reduced {
                    command.arg("--reduce-safety");
                }
                if !expected.is_empty() {
                    command.arg("--trace").arg(&trace);
                }
                let output = command.output().unwrap();
                assert_eq!(
                    output.status.code(),
                    Some(i32::from(!expected.is_empty())),
                    "{command:?}: {output:?}"
                );
                let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(report["request"]["scenario"], scenario);
                assert_eq!(report["request"]["property"], property);
                let verdict = if reduced {
                    &report["check"]["result"]["verdict"]["kind"]
                } else {
                    &report["result"]["verdict"]
                };
                if expected.is_empty() {
                    assert_eq!(verdict, "holds", "{command:?}");
                    continue;
                }
                assert_eq!(verdict, "violation", "{command:?}");
                let replayed =
                    model_workbench::replay(&document, &fs::read(trace).unwrap(), None).unwrap();
                assert_eq!(replayed.selection.scenario, scenario);
                assert_eq!(replayed.selection.property, property);
                assert_eq!(
                    replayed
                        .witness
                        .steps
                        .iter()
                        .map(|step| step.action.as_str())
                        .collect::<Vec<_>>(),
                    expected,
                    "{command:?}"
                );
            }
        }
    }
}

#[path = "reduced_safety/selection.rs"]
mod selection;
