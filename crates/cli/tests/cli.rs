use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

const LOCK: &str = "examples/fair-lock/fair_lock.model";
const PACKAGES: &str = "examples/pip/packages.model";
const ROLLBACK: &str = "examples/rollback/rollback.model";

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .unwrap()
}

fn assert_run(args: &[&str], code: i32, evidence: &[&str]) {
    let output = run(args);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}\n{stdout}\n{stderr}"
    );
    for part in evidence {
        assert!(
            stdout.contains(part) || stderr.contains(part),
            "missing {part:?}\n{stdout}\n{stderr}"
        );
    }
}

#[test]
fn all_fixed_queries_render_verdict_and_evidence() {
    for (file, scenario, property, exit, evidence) in [
        (
            LOCK,
            "Weak",
            "BothWaiting",
            0,
            &["verdict=found", "request(c=alice)", "request(c=bob)"][..],
        ),
        (
            LOCK,
            "Weak",
            "MutualExclusion",
            0,
            &["verdict=holds", "states=8"],
        ),
        (
            LOCK,
            "Strong",
            "MutualExclusion",
            0,
            &["verdict=holds", "states=8"],
        ),
        (
            ROLLBACK,
            "fifo",
            "Quiescent",
            0,
            &["verdict=found", "deliver("],
        ),
        (
            ROLLBACK,
            "reorderable",
            "Quiescent",
            0,
            &["verdict=found", "deliver("],
        ),
        (
            ROLLBACK,
            "fifo",
            "ConvergedWhenQuiescent",
            0,
            &["verdict=holds", "states=6"],
        ),
        (
            ROLLBACK,
            "reorderable",
            "ConvergedWhenQuiescent",
            1,
            &["verdict=violation", "intent={bus: V1}", "running={bus: V2}"],
        ),
        (
            PACKAGES,
            "fixture",
            "InstalledDependencies",
            1,
            &[
                "verdict=violation",
                "install(p=app)",
                "install(p=lib2)",
                "installed={app, lib2}",
            ],
        ),
    ] {
        assert_run(
            &[
                "check",
                file,
                "--scenario",
                scenario,
                "--property",
                property,
            ],
            exit,
            evidence,
        );
    }
}

#[test]
fn trace_is_replayable_and_existing_file_is_preserved() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("trace.json");
    let trace = path.to_str().unwrap();
    let check = [
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "BothWaiting",
        "--trace",
        trace,
    ];
    assert_run(&check, 0, &["verdict=found"]);
    let before = fs::read(&path).unwrap();
    assert_run(&["replay", LOCK, trace], 0, &["verdict=valid-replay"]);
    assert_run(
        &["replay", LOCK, trace, "--work-limit", "0"],
        3,
        &["cutoff"],
    );
    assert_run(&["replay", ROLLBACK, trace], 2, &["source digest"]);
    assert_run(&check, 2, &["cannot publish"]);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn cli_uses_separate_input_and_cutoff_exit_codes() {
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--work-limit",
            "0",
        ],
        3,
        &["verdict=cutoff", "work=0"],
    );
    assert_run(
        &["check", LOCK, "--scenario", "Weak"],
        2,
        &["missing --property"],
    );
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("invalid.model");
    fs::write(&path, [0xff]).unwrap();
    assert_run(
        &[
            "check",
            path.to_str().unwrap(),
            "--scenario",
            "S",
            "--property",
            "P",
        ],
        2,
        &["not UTF-8"],
    );
}

#[test]
fn closed_output_pipe_is_an_io_error() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("closed-pipe.json");
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args([
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--trace",
        ])
        .arg(&trace)
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("cannot write report")
    );
    assert_run(
        &["replay", LOCK, trace.to_str().unwrap()],
        0,
        &["verdict=valid-replay"],
    );
}

#[test]
fn discovers_an_instance_and_replays_a_generated_path() {
    assert_run(
        &[
            "check",
            PACKAGES,
            "--scenario",
            "inferred",
            "--property",
            "VersionClash",
            "--work-limit",
            "100000000",
        ],
        0,
        &[
            "verdict=instance-found",
            "transition_work=0",
            "instance name=",
            "@Package#0",
        ],
    );
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("generated.json");
    let path = trace.to_str().unwrap();
    assert_run(
        &[
            "check",
            PACKAGES,
            "--scenario",
            "inferred",
            "--property",
            "InstalledDependencies",
            "--work-limit",
            "100000000",
            "--trace",
            path,
        ],
        1,
        &["verdict=violation", "instance name=", "install("],
    );
    assert_run(
        &["replay", PACKAGES, path],
        0,
        &["verdict=valid-replay", "instance name="],
    );
}

#[test]
fn temporal_lasso_uses_the_same_check_and_replay_commands() {
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("fair.json");
    let path = trace.to_str().unwrap();
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "NoStarvation",
            "--trace",
            path,
        ],
        1,
        &[
            "verdict=violation",
            "states=8",
            "trigger at state",
            "loop starts at state",
        ],
    );
    assert_run(
        &["replay", LOCK, path],
        0,
        &["verdict=valid-replay", "loop starts at state"],
    );
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Strong",
            "--property",
            "NoStarvation",
        ],
        0,
        &["verdict=holds", "states=8"],
    );
}

#[test]
fn retry_exchange_replays_success_double_apply_and_starvation() {
    let model = "examples/retry-ack/retry_ack.model";
    let temp = tempfile::tempdir().unwrap();
    for (scenario, property, exit, verdict, action) in [
        ("Strong", "Completed", 0, "verdict=found", "receiveAck()"),
        (
            "Broken",
            "AtMostOnce",
            1,
            "verdict=violation",
            "effect=Repeated",
        ),
        (
            "Weak",
            "EventuallyAcked",
            1,
            "verdict=violation",
            "loop starts at state",
        ),
    ] {
        let trace = temp.path().join(format!("{scenario}.json"));
        let path = trace.to_str().unwrap();
        assert_run(
            &[
                "check",
                model,
                "--scenario",
                scenario,
                "--property",
                property,
                "--trace",
                path,
            ],
            exit,
            &[verdict, action],
        );
        assert_run(
            &["replay", model, path],
            0,
            &["verdict=valid-replay", action],
        );
    }
    assert_run(
        &[
            "check",
            model,
            "--scenario",
            "Strong",
            "--property",
            "EventuallyAcked",
        ],
        0,
        &["verdict=holds", "states=15", "named_edges=22"],
    );
}

#[test]
fn check_and_replay_write_a_mermaid_diagram() {
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("trace.json");
    let style = temp.path().join("style.json");
    let checked = temp.path().join("checked.mmd");
    let replayed = temp.path().join("replayed.mmd");
    fs::write(
        &style,
        r#"{"actions": {"request": {"from": "Client", "to": "Lock", "label": "{c} asks for the lock"}},
            "properties": {"BothWaiting": "both clients wait"}}"#,
    )
    .unwrap();
    let style = style.to_str().unwrap();
    let check = [
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "BothWaiting",
        "--trace",
        trace.to_str().unwrap(),
        "--mermaid",
        checked.to_str().unwrap(),
        "--diagram-style",
        style,
        "--caption",
        "Both clients end up waiting",
    ];
    assert_run(&check, 0, &["verdict=found"]);
    let diagram = fs::read_to_string(&checked).unwrap();
    assert!(
        diagram.starts_with("---\ntitle: \"Both clients end up waiting\"\n---\nsequenceDiagram\n")
    );
    assert!(diagram.contains("participant p0 as Client\n    participant p1 as Lock\n"));
    assert!(
        diagram.contains("p0->>p1: 1. alice asks for the lock\n"),
        "{diagram}"
    );
    assert!(diagram.ends_with("reached BothWaiting: both clients wait\n"));
    let replay = [
        "replay",
        LOCK,
        trace.to_str().unwrap(),
        "--mermaid",
        replayed.to_str().unwrap(),
        "--diagram-style",
        style,
        "--caption",
        "Both clients end up waiting",
    ];
    assert_run(&replay, 0, &["verdict=valid-replay"]);
    assert_eq!(
        fs::read_to_string(&replayed)
            .unwrap()
            .replace("replayed BothWaiting", "reached BothWaiting"),
        diagram
    );
    // An existing diagram is kept; the report still prints before the command fails.
    assert_run(&replay, 2, &["verdict=valid-replay", "cannot publish"]);
}

#[test]
fn drawing_flags_are_validated_and_misses_are_reported() {
    let base = [
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "BothWaiting",
    ];
    for flags in [
        &["--lane", "request=Client:Lock"][..],
        &["--caption", "x"][..],
        &["--diagram-detail", "full"][..],
        &["--diagram-style", "style.json"][..],
    ] {
        assert_run(&[&base[..], flags].concat(), 2, &["requires --mermaid"]);
    }
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("d.mmd");
    let out = out.to_str().unwrap();
    for bad in [
        "request",
        "request=Client",
        "=Client:Lock",
        "request=:Lock",
        "request=A:B:C",
    ] {
        assert_run(
            &[&base[..], &["--mermaid", out, "--lane", bad][..]].concat(),
            2,
            &["--lane requires ACTION=FROM:TO"],
        );
    }
    assert_run(
        &[
            &base[..],
            &[
                "--mermaid",
                out,
                "--lane",
                "request=A:B",
                "--lane",
                "request=C:D",
            ][..],
        ]
        .concat(),
        2,
        &["--lane repeats action request"],
    );
    assert_run(
        &[
            &base[..],
            &["--mermaid", out, "--diagram-detail", "verbose"][..],
        ]
        .concat(),
        2,
        &["--diagram-detail requires explained or full"],
    );
    assert_run(
        &[&base[..], &["--mermaid", out, "--lane", "nosuch=A:B"][..]].concat(),
        0,
        &["note: style or lane action nosuch matched no step of this witness"],
    );
    let bad_style = temp.path().join("bad.json");
    fs::write(&bad_style, r#"{"bad": 1}"#).unwrap();
    let misspelt = temp.path().join("misspelt.json");
    fs::write(&misspelt, r#"{"variables": {"phse": "phase"}}"#).unwrap();
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--mermaid",
            out,
            "--diagram-style",
            bad_style.to_str().unwrap(),
        ],
        2,
        &["diagram style"],
    );
    let misspelt_out = temp.path().join("misspelt.mmd");
    assert_run(
        &[
            &base[..],
            &[
                "--mermaid",
                misspelt_out.to_str().unwrap(),
                "--diagram-style",
                misspelt.to_str().unwrap(),
            ][..],
        ]
        .concat(),
        0,
        &["note: style variable phse is not a variable of the model"],
    );
    let holds = temp.path().join("holds.mmd");
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--mermaid",
            holds.to_str().unwrap(),
        ],
        0,
        &["verdict=holds", "no witness"],
    );
    assert!(!holds.exists());
}

const EXPECTING: &str = "model E {
  var x: Bool
  init { not x }
  action flip() when true { x := not x }
  invariant AlwaysFalse = not x
  predicate IsTrue = x
  scenario S {}
  check AlwaysFalse in S expect violation
  find reachable IsTrue in S EXPECT_REACH
}";

fn expecting(reach: &str) -> (tempfile::TempDir, String) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("e.model");
    fs::write(&path, EXPECTING.replace("EXPECT_REACH", reach)).unwrap();
    let path = path.to_str().unwrap().to_owned();
    (temp, path)
}

#[test]
fn a_declared_expectation_decides_the_exit_status() {
    let (_temp, model) = expecting("expect unreachable");
    // A violation the query expects passes.
    assert_run(
        &[
            "check",
            &model,
            "--scenario",
            "S",
            "--property",
            "AlwaysFalse",
        ],
        0,
        &["verdict=violation", "expect=violation met"],
    );
    // A found the query does not expect fails, naming the query, want and got.
    let output = run(&["check", &model, "--scenario", "S", "--property", "IsTrue"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("expect=unreachable unmet"));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "expectation failed: find reachable IsTrue in S expects unreachable, got found\n"
    );
    // A cutoff is unresolved, not met or unmet.
    assert_run(
        &[
            "check",
            &model,
            "--scenario",
            "S",
            "--property",
            "IsTrue",
            "--work-limit",
            "1",
        ],
        3,
        &["verdict=cutoff", "expect=unreachable unresolved"],
    );
}

#[test]
fn without_an_expectation_the_exit_status_is_unchanged() {
    let (_temp, model) = expecting("");
    let output = run(&["check", &model, "--scenario", "S", "--property", "IsTrue"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("expect="));
}

#[test]
fn check_all_reports_discovered_states_per_query() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("states.model");
    fs::write(
        &model,
        "model Counts {
          var x: Bool
          init { not x }
          action flip() when true { x := not x }
          predicate BeforeFlip = not x
          predicate AfterFlip = x
          scenario S {}
          find reachable BeforeFlip in S expect found
          find reachable AfterFlip in S expect found
        }",
    )
    .unwrap();
    let model = model.to_str().unwrap();
    let all = run(&["check", model, "--all"]);
    let stdout = String::from_utf8(all.stdout).unwrap();
    assert_eq!(all.status.code(), Some(0), "{stdout}");
    let mut lines = stdout.lines();
    for (property, count) in [("BeforeFlip", "states=1"), ("AfterFlip", "states=2")] {
        let line = lines.next().unwrap();
        assert!(line.contains(property), "{line}");
        assert_eq!(line.split_whitespace().last(), Some(count), "{line}");
        let single = run(&["check", model, "--scenario", "S", "--property", property]);
        assert_eq!(single.status.code(), Some(0));
        let single_stdout = String::from_utf8(single.stdout).unwrap();
        assert!(single_stdout.split_whitespace().any(|word| word == count));
    }
    assert_eq!(
        lines.next(),
        Some("queries=2 ok=2 failed=0 cutoff=0 errors=0 with_expect=2")
    );
    assert_eq!(lines.next(), None);
}

#[test]
fn check_all_runs_every_query_and_fails_on_any_mismatch() {
    let (_temp, model) = expecting("expect found");
    let traces = _temp.path().join("traces");
    let output = run(&[
        "check",
        &model,
        "--all",
        "--trace-dir",
        traces.to_str().unwrap(),
    ]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("ok         check AlwaysFalse in S verdict=violation expect=violation")
    );
    assert!(stdout.contains("ok         find reachable IsTrue in S verdict=found expect=found"));
    assert!(stdout.ends_with("queries=2 ok=2 failed=0 cutoff=0 errors=0 with_expect=2\n"));
    for name in ["S-AlwaysFalse.trace.json", "S-IsTrue.trace.json"] {
        let trace = traces.join(name);
        assert_run(
            &["replay", &model, trace.to_str().unwrap()],
            0,
            &["valid-replay"],
        );
    }

    let (_temp, model) = expecting("expect unreachable");
    assert_run(
        &["check", &model, "--all"],
        1,
        &[
            "FAILED     find reachable IsTrue in S verdict=found expect=unreachable",
            "expectation failed: find reachable IsTrue in S expects unreachable, got found",
            "queries=2 ok=1 failed=1",
        ],
    );
    // Without an expectation a query passes as a single check would: holds and found.
    let (_temp, model) = expecting("");
    assert_run(
        &["check", &model, "--all"],
        0,
        &["expect=none", "with_expect=1"],
    );
    assert_run(
        &["check", &model, "--all", "--work-limit", "1"],
        3,
        &["cutoff=2"],
    );
}

#[test]
fn check_all_replaces_its_traces_and_an_error_outranks_a_failure() {
    let (temp, model) = expecting("expect found");
    let traces = temp.path().join("traces");
    let args = [
        "check",
        &model,
        "--all",
        "--trace-dir",
        traces.to_str().unwrap(),
    ];
    assert_run(&args, 0, &["ok=2"]);
    assert_run(&args, 0, &["ok=2 failed=0 cutoff=0 errors=0"]);

    // One query fails its expectation, and a temporal one cannot run: its body
    // names an invariant it cannot read.
    let broken = EXPECTING
        .replace("EXPECT_REACH", "expect unreachable\n  check Back in S")
        .replace(
            "  scenario S {}",
            "  temporal Back = always(IsTrue implies eventually(AlwaysFalse))\n  scenario S {}",
        );
    let path = temp.path().join("broken.model");
    fs::write(&path, broken).unwrap();
    let output = run(&["check", path.to_str().unwrap(), "--all"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("failed=1 cutoff=0 errors=1"), "{stdout}");
    assert!(stdout.contains("error      check Back in S\n"), "{stdout}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("error: check Back in S: "));
}

#[test]
fn instance_expectations_and_pinned_checks() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("i.model");
    fs::write(
        &path,
        "model I {
          const on: Bool
          predicate On = on
          scenario S {}
          find instance On in S expect not_found
        }",
    )
    .unwrap();
    let model = path.to_str().unwrap();
    let configuration = temp.path().join("on.json");
    let output = run(&[
        "check",
        model,
        "--scenario",
        "S",
        "--property",
        "On",
        "--instance-out",
        configuration.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "expectation failed: find instance On in S expects instance-not-found, got instance-found\n"
    );
    // One pinned configuration is not judged against a claim about all of them.
    let output = run(&[
        "check",
        model,
        "--scenario",
        "S",
        "--property",
        "On",
        "--instance",
        configuration.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("expect="));
}

#[test]
fn check_all_rejects_flags_that_name_one_query() {
    let (_temp, model) = expecting("");
    for (flag, value) in [
        ("--scenario", "S"),
        ("--property", "IsTrue"),
        ("--trace", "t.json"),
        ("--instance", "i.json"),
        ("--instance-out", "o.json"),
        ("--mermaid", "d.mmd"),
    ] {
        assert_run(
            &["check", &model, "--all", flag, value],
            2,
            &[&format!("--all cannot be combined with {flag}")],
        );
    }
    assert_run(
        &[
            "check",
            &model,
            "--scenario",
            "S",
            "--property",
            "IsTrue",
            "--trace-dir",
            "d",
        ],
        2,
        &["--trace-dir requires --all"],
    );
    assert_run(&["check", &model], 2, &["missing --scenario (or --all)"]);
}

fn check_example_expectations(
    base: &str,
    scenario: &str,
    property: &str,
    other_violations: &[&str],
    query_count: u32,
    witness_depth: usize,
) {
    use model_workbench::{prepare, replay};

    let query = format!("check {property} in {scenario}");
    assert_eq!(base.matches(&query).count(), 1);
    let mut annotated = base.to_owned();
    for &violation in other_violations {
        assert_eq!(base.matches(violation).count(), 1);
        annotated = annotated.replacen(violation, &format!("{violation} expect violation"), 1);
    }
    let temp = tempfile::tempdir().unwrap();
    let model_file = temp.path().join("example.model");
    let model = model_file.to_str().unwrap();
    let selection = [
        "check",
        model,
        "--scenario",
        scenario,
        "--property",
        property,
    ];
    let mut baseline_witness = None;
    for (index, (source, code, judgement)) in [
        (base.to_owned(), 1, None),
        (
            annotated.replacen(&query, &format!("{query} expect violation"), 1),
            0,
            Some("expect=violation met"),
        ),
        (
            annotated.replacen(&query, &format!("{query} expect holds"), 1),
            1,
            Some("expect=holds unmet"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        fs::write(&model_file, &source).unwrap();
        let trace_file = temp.path().join(format!("example-{index}.trace.json"));
        let trace = trace_file.to_str().unwrap();
        let trace_args = [selection.as_slice(), &["--trace", trace]].concat();
        let output = run(&trace_args);
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(code), "{stdout}");
        assert!(stdout.contains("verdict=violation"), "{stdout}");
        if let Some(judgement) = judgement {
            assert!(stdout.contains(judgement), "{stdout}");
        } else {
            assert!(!stdout.contains("expect="), "{stdout}");
        }
        assert_run(
            &["check", model, "--all"],
            code,
            &[&format!("queries={query_count}")],
        );
        assert_run(&["replay", model, trace], 0, &["verdict=valid-replay"]);
        let document = prepare(&source).unwrap();
        let trace_bytes = fs::read(&trace_file).unwrap();
        let witness = replay(&document, &trace_bytes, None).unwrap().witness;
        if let Some(baseline) = &baseline_witness {
            assert_eq!(baseline, &witness);
            assert!(replay(&prepare(base).unwrap(), &trace_bytes, None).is_err());
        } else {
            assert_eq!(witness.steps.len(), witness_depth);
            baseline_witness = Some(witness);
        }
    }

    fs::write(
        &model_file,
        annotated.replacen(&query, &format!("{query} expect violation"), 1),
    )
    .unwrap();
    assert_run(
        &[selection.as_slice(), &["--work-limit", "0"]].concat(),
        3,
        &["verdict=cutoff", "expect=violation unresolved"],
    );
    assert_run(
        &["check", model, "--all", "--work-limit", "0"],
        3,
        &[&format!("cutoff={query_count}")],
    );

    fs::write(
        &model_file,
        base.replacen(&query, &format!("{query} expect unreachable"), 1),
    )
    .unwrap();
    assert_run(&selection, 2, &["expect"]);
    assert_run(&["check", model, "--all"], 2, &["expect"]);
}

#[test]
fn example_annotations_change_judgement_but_keep_the_witness() {
    check_example_expectations(
        include_str!("../../../examples/rollback/rollback.model"),
        "reorderable",
        "ConvergedWhenQuiescent",
        &[],
        4,
        4,
    );
    check_example_expectations(
        include_str!("../../../examples/durable-inbox/durable_inbox.model"),
        "Split",
        "AtMostOnce",
        &[
            "check AtMostOnce in Forgotten",
            "check AckedEffect in LostEffect",
        ],
        11,
        5,
    );
}

#[test]
fn bounded_invariant_progress_is_opt_in_for_one_check() {
    const MODEL: &str = "examples/two-phase-commit/two_phase_commit.model";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(MODEL);
    let document = model_workbench::prepare(&fs::read_to_string(path).unwrap()).unwrap();
    let complete = model_workbench::check(&document, "Safe", "Consistent", None).unwrap();
    assert_eq!(complete.outcome, model_workbench::Outcome::Holds);
    let limit = (complete.stats.work / 2).to_string();
    let mut args = vec![
        "check",
        MODEL,
        "--scenario",
        "Safe",
        "--property",
        "Consistent",
        "--work-limit",
        &limit,
    ];
    let ordinary = run(&args);
    assert_eq!(ordinary.status.code(), Some(3));
    args.push("--progress");
    let observed = run(&args);
    assert_eq!(observed.status.code(), Some(3));
    assert_eq!(observed.stderr, ordinary.stderr);
    let ordinary = String::from_utf8(ordinary.stdout).unwrap();
    let observed = String::from_utf8(observed.stdout).unwrap();
    assert!(observed.starts_with(&ordinary), "{observed}");
    assert!(observed.contains("verdict=cutoff"), "{observed}");
    assert!(observed.contains("progress=invariant-cutoff"), "{observed}");
    assert!(observed.contains("predicate_checked="), "{observed}");
    assert!(
        observed.contains("active_instance_checked_through_depth="),
        "{observed}"
    );

    assert_run(
        &["check", MODEL, "--all", "--progress"],
        2,
        &["--all cannot be combined with --progress"],
    );
    let complete = run(&[
        "check",
        MODEL,
        "--scenario",
        "Safe",
        "--property",
        "Consistent",
        "--progress",
    ]);
    assert_eq!(complete.status.code(), Some(0));
    assert!(
        !String::from_utf8(complete.stdout)
            .unwrap()
            .contains("progress=")
    );
}
