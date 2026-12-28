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

fn json_check(args: &[&str], expected_exit: i32) -> serde_json::Value {
    use std::str;

    let result = run(args);
    assert_eq!(
        result.status.code(),
        Some(expected_exit),
        "{args:?}: {} / {}",
        str::from_utf8(&result.stdout).unwrap(),
        str::from_utf8(&result.stderr).unwrap()
    );
    let parsed: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(parsed["schema"], "model-workbench/check/v1");
    parsed
}

#[test]
fn json_check_shares_verdict_and_work_with_text_at_each_limit() {
    for limit in ["0", "1", "64", "512", "18446744073709551615"] {
        let args = [
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--work-limit",
            limit,
            "--progress",
        ];
        let text = run(&args);
        let json = json_check(
            &[&args[..], &["--json-v1"]].concat(),
            text.status.code().unwrap(),
        );
        let result = &json["result"];
        assert!(json["diagnostic"].is_null(), "{json}");
        assert_eq!(json["request"]["options"]["work_limit"], limit);
        assert_eq!(json["source_sha256"].as_str().unwrap().len(), 64);
        let text = String::from_utf8(text.stdout).unwrap();
        assert!(text.contains(&format!(
            "verdict={} work={} states={}",
            result["verdict"].as_str().unwrap(),
            result["stats"]["work"].as_str().unwrap(),
            result["stats"]["states"].as_str().unwrap(),
        )));
        if !result["progress"].is_null() {
            assert_eq!(result["verdict"], "cutoff");
            assert_eq!(result["progress"]["kind"], "invariant_cutoff");
        }
    }
}

#[test]
fn json_check_preserves_expected_violation_and_distinguishes_saved_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("expected.model");
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(ROLLBACK);
    let expected = fs::read_to_string(source).unwrap().replace(
        "check ConvergedWhenQuiescent in reorderable",
        "check ConvergedWhenQuiescent in reorderable expect violation",
    );
    fs::write(&model, &expected).unwrap();
    let trace = dir.path().join("test.trace.json");
    let args = [
        "check",
        model.to_str().unwrap(),
        "--scenario",
        "reorderable",
        "--property",
        "ConvergedWhenQuiescent",
        "--trace",
        trace.to_str().unwrap(),
        "--json-v1",
    ];
    let first = json_check(&args, 0);
    assert_eq!(first["result"]["verdict"], "violation");
    assert_eq!(first["result"]["expectation"], "violation");
    assert_eq!(first["result"]["judgement"], "met");
    assert_eq!(first["evidence"]["trace"]["status"], "saved");
    assert_run(&["replay", args[1], args[7]], 0, &[]);
    let bytes = fs::read(&trace).unwrap();
    assert_eq!(first["evidence"]["trace"]["sha256"], json_digest(&bytes));
    assert_eq!(first["source_sha256"], json_digest(expected.as_bytes()));

    let second = json_check(&args, 2);
    assert_eq!(second["result"], first["result"]);
    assert_eq!(second["evidence"]["trace"]["status"], "failed");
    assert_eq!(second["diagnostic"]["kind"], "input");
    assert_eq!(fs::read(&trace).unwrap(), bytes);
}

#[test]
fn json_check_distinguishes_input_resource_diagnostic_from_search_cutoff() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("too-large.model");
    fs::write(&model, vec![b' '; model_workbench::SOURCE_BYTE_LIMIT + 1]).unwrap();
    let json = json_check(
        &[
            "check",
            model.to_str().unwrap(),
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--json-v1",
        ],
        3,
    );
    assert!(json["result"].is_null());
    assert!(json["source_sha256"].is_null());
    assert_eq!(json["diagnostic"]["kind"], "cutoff");
}

fn json_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;

    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hash, byte| {
            write!(hash, "{byte:02x}").unwrap();
            hash
        })
}

#[test]
fn json_check_binds_diagnostic_to_invalid_utf8_source() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("invalid.model");
    fs::write(&model, [255]).unwrap();
    let json = json_check(
        &[
            "check",
            model.to_str().unwrap(),
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--json-v1",
        ],
        2,
    );
    assert!(json["result"].is_null());
    assert_eq!(json["diagnostic"]["kind"], "input");
    assert_eq!(json["source_sha256"], json_digest(&[255]));
}

#[test]
fn json_check_reports_a_pinned_instance_and_an_unavailable_trace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock.instance.json");
    let instance = json_check(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--instance-out",
            path.to_str().unwrap(),
            "--json-v1",
        ],
        0,
    );
    assert_eq!(instance["evidence"]["instance"]["status"], "saved");
    let trace = dir.path().join("unused.trace.json");
    let check = json_check(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--instance",
            path.to_str().unwrap(),
            "--trace",
            trace.to_str().unwrap(),
            "--json-v1",
        ],
        0,
    );
    assert_eq!(check["request"]["instance_requested"], true);
    assert!(check["request"]["instance"].is_object());
    assert_eq!(check["result"]["verdict"], "holds");
    assert!(check["result"]["expectation"].is_null());
    assert_eq!(check["evidence"]["trace"]["status"], "unavailable");
    assert!(!trace.exists());
}

#[test]
fn temporal_cutoff_progress_does_not_change_the_verdict_or_report_prefix() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(LOCK);
    let document = model_workbench::prepare(&fs::read_to_string(path).unwrap()).unwrap();
    let complete = model_workbench::check(&document, "Weak", "NoStarvation", None).unwrap();
    assert_eq!(complete.outcome, model_workbench::Outcome::Violation);
    let limit = (complete.stats.work - 1).to_string();
    let mut args = vec![
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "NoStarvation",
        "--work-limit",
        &limit,
    ];
    let ordinary = run(&args);
    assert_eq!(ordinary.status.code(), Some(3));
    args.push("--progress");
    let observed = run(&args);
    assert_eq!(observed.status.code(), Some(3));
    assert_eq!(observed.stderr, ordinary.stderr);
    assert!(observed.stdout.starts_with(&ordinary.stdout));
    assert_eq!(
        &observed.stdout[ordinary.stdout.len()..],
        b"progress=temporal-cutoff phase=witness graph_complete=true\n"
    );
    args.push("--json-v1");
    let observed = json_check(&args, 3);
    assert_eq!(
        observed["result"]["progress"],
        serde_json::json!({"kind": "temporal_cutoff", "phase": "witness", "graph_complete": true}),
    );
    let mut plain = args;
    plain.retain(|flag| *flag != "--progress");
    let plain = json_check(&plain, 3);
    assert!(plain["result"]["progress"].is_null());
    assert_eq!(plain["result"]["stats"], observed["result"]["stats"]);
    assert_eq!(plain["result"]["verdict"], observed["result"]["verdict"]);
}

fn batch_json(args: &[&str], expected: i32) -> serde_json::Value {
    let text = run(args);
    let output = run(&[args, &["--json-v1"]].concat());
    assert_eq!(text.status.code(), Some(expected));
    assert_eq!(output.status.code(), text.status.code());
    assert_eq!(output.stderr, text.stderr);
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn check_all_json_preserves_order_and_separates_diagnostics_from_verdicts() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("mixed.model");
    let broken = EXPECTING
        .replace("EXPECT_REACH", "expect unreachable\n  check Back in S")
        .replace(
            "  scenario S {}",
            "  temporal Back = always(IsTrue implies eventually(AlwaysFalse))\n  scenario S {}",
        );
    fs::write(&model, broken).unwrap();
    let args = ["check", model.to_str().unwrap(), "--all"];
    let report = batch_json(&args, 2);
    assert_eq!(report["schema"], "model-workbench/check-all/v1");
    assert_eq!(report["request"]["work_limit_scope"], "per_query");
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["query"]["property"], "AlwaysFalse");
    assert_eq!(rows[0]["query"]["kind"], "invariant");
    assert_eq!(rows[0]["query"]["expectation"], "violation");
    assert_eq!(rows[0]["result"]["verdict"], "violation");
    assert_eq!(rows[0]["result"]["judgement"], "met");
    assert_eq!(rows[1]["query"]["property"], "IsTrue");
    assert_eq!(rows[1]["result"]["judgement"], "unmet");
    assert_eq!(rows[2]["query"]["property"], "Back");
    assert_eq!(rows[2]["status"], "check_error");
    assert!(rows[2]["result"].is_null());
    assert!(rows[2]["diagnostic"].is_object());
    assert_eq!(report["totals"]["completed"], "2");
    assert_eq!(report["totals"]["failed"], "1");
    assert_eq!(report["totals"]["check_diagnostics"], "1");

    let report = batch_json(&[&args[..], &["--work-limit", "1"]].concat(), 2);
    assert_eq!(report["request"]["options"]["work_limit"], "1");
    assert_eq!(report["rows"][0]["result"]["verdict"], "cutoff");
    assert_eq!(report["rows"][1]["result"]["verdict"], "cutoff");
    assert_eq!(report["totals"]["work_cutoffs"], "2");
    assert_eq!(report["totals"]["check_diagnostics"], "1");
}

#[test]
fn check_all_json_separates_failed_writes_and_saves_later_traces() {
    use sha2::{Digest, Sha256};

    let (temp, model) = expecting("expect found");
    let traces = temp.path().join("traces");
    fs::create_dir_all(traces.join("S-AlwaysFalse.trace.json")).unwrap();
    let report = batch_json(
        &[
            "check",
            &model,
            "--all",
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        2,
    );
    assert_eq!(report["rows"][0]["status"], "publication_error");
    assert_eq!(report["rows"][0]["result"]["verdict"], "violation");
    assert_eq!(report["rows"][0]["trace"]["status"], "failed");
    assert!(report["rows"][0]["trace"]["sha256"].is_null());
    let trace = &report["rows"][1]["trace"];
    assert_eq!(trace["status"], "saved");
    assert_eq!(trace["name"], "S-IsTrue.trace.json");
    let bytes = fs::read(traces.join(trace["name"].as_str().unwrap())).unwrap();
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(trace["sha256"], digest);
    assert_eq!(report["totals"]["completed"], "2");
    assert_eq!(report["totals"]["publication_errors"], "1");
    assert_eq!(report["totals"]["ok"], "1");
}

#[test]
fn check_all_json_distinguishes_unknown_unstarted_and_empty_query_lists() {
    let (temp, model) = expecting("expect found");
    let bad_directory = temp.path().join("file");
    fs::write(&bad_directory, "").unwrap();
    let report = batch_json(
        &[
            "check",
            &model,
            "--all",
            "--trace-dir",
            bad_directory.to_str().unwrap(),
        ],
        2,
    );
    assert_eq!(report["totals"]["queries"], "2");
    assert_eq!(report["totals"]["unstarted"], "2");
    assert_eq!(report["rows"][0]["query"]["property"], "AlwaysFalse");
    assert_eq!(report["rows"][0]["status"], "unstarted");
    assert!(report["rows"][0]["result"].is_null());
    assert_eq!(report["diagnostic"]["kind"], "input");

    let invalid = temp.path().join("invalid.model");
    for bytes in [b"model {".as_slice(), b"model \xff".as_slice()] {
        use sha2::{Digest, Sha256};

        fs::write(&invalid, bytes).unwrap();
        let report = batch_json(&["check", invalid.to_str().unwrap(), "--all"], 2);
        let digest: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(report["source_sha256"], digest);
        assert!(report["totals"]["queries"].is_null());
        assert_eq!(report["rows"], serde_json::json!([]));
        assert_eq!(report["diagnostic"]["kind"], "input");
    }

    let empty = temp.path().join("empty.model");
    fs::write(&empty, "model Empty { scenario S {} }").unwrap();
    let report = batch_json(&["check", empty.to_str().unwrap(), "--all"], 0);
    assert_eq!(report["totals"]["queries"], "0");
    assert_eq!(report["rows"], serde_json::json!([]));
    assert!(report["diagnostic"].is_null());
}

#[test]
fn compare_runs_aligns_single_and_batch_checks_independently_of_row_order() {
    let dir = tempfile::tempdir().unwrap();
    let before_path = dir.path().join("before.json");
    let after_path = dir.path().join("after.json");
    let before = json_check(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--json-v1",
        ],
        0,
    );
    let after = run(&["check", LOCK, "--all", "--json-v1"]);
    fs::write(&before_path, serde_json::to_vec(&before).unwrap()).unwrap();
    fs::write(&after_path, &after.stdout).unwrap();
    let args = [
        "compare-runs",
        before_path.to_str().unwrap(),
        after_path.to_str().unwrap(),
    ];
    let initial = run(&args);
    assert_eq!(initial.status.code(), Some(0), "{:?}", initial.stderr);
    let text = String::from_utf8(initial.stdout.clone()).unwrap();
    assert!(
        text.contains(
            "scenario=\"Weak\" property=\"MutualExclusion\" comparison=matching_completed"
        )
    );
    assert!(text.contains("comparison=only_after"));

    let mut reordered: serde_json::Value = serde_json::from_slice(&after.stdout).unwrap();
    reordered["rows"].as_array_mut().unwrap().reverse();
    fs::write(&after_path, serde_json::to_vec(&reordered).unwrap()).unwrap();
    assert_eq!(run(&args).stdout, initial.stdout);

    let rows = reordered["rows"].as_array_mut().unwrap();
    let repeated = rows[0].clone();
    rows.push(repeated);
    reordered["totals"]["queries"] = serde_json::json!(rows.len().to_string());
    fs::write(&after_path, serde_json::to_vec(&reordered).unwrap()).unwrap();
    assert_run(&args, 2, &["duplicate scenario and property"]);
}

#[test]
fn compare_runs_distinguishes_cutoff_diagnostic_and_unknown_inventory() {
    let dir = tempfile::tempdir().unwrap();
    let completed = dir.path().join("completed.json");
    let partial = dir.path().join("partial.json");
    let unknown = dir.path().join("unknown.json");
    let malformed = dir.path().join("invalid.model");
    let args = [
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "MutualExclusion",
        "--json-v1",
    ];
    fs::write(&completed, run(&args).stdout).unwrap();
    fs::write(
        &partial,
        run(&[&args[..], &["--work-limit", "0"]].concat()).stdout,
    )
    .unwrap();
    fs::write(&malformed, "broken").unwrap();
    fs::write(
        &unknown,
        run(&["check", malformed.to_str().unwrap(), "--all", "--json-v1"]).stdout,
    )
    .unwrap();
    let completed = completed.to_str().unwrap();
    let partial = partial.to_str().unwrap();
    let unknown = unknown.to_str().unwrap();
    assert_run(
        &["compare-runs", completed, partial],
        0,
        &[
            "changed=options",
            "comparison=cutoff_after_completion before=holds after=cutoff",
        ],
    );
    assert_run(
        &["compare-runs", partial, completed],
        0,
        &["comparison=completed_after_cutoff before=cutoff after=holds"],
    );
    assert_run(
        &["compare-runs", partial, partial],
        0,
        &["comparison=matching_cutoff"],
    );
    assert_run(
        &["compare-runs", completed, unknown],
        0,
        &[
            "after_inventory=unknown",
            "after_setup=",
            "comparison=unknown_after",
        ],
    );

    let mut bad: serde_json::Value = serde_json::from_slice(&fs::read(completed).unwrap()).unwrap();
    bad["result"]["selection"]["scenario"] = serde_json::json!("wrong");
    fs::write(unknown, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert_run(
        &["compare-runs", completed, unknown],
        2,
        &["result selection disagrees"],
    );
    bad["schema"] = serde_json::json!("model-workbench/check/v2");
    fs::write(unknown, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert_run(
        &["compare-runs", completed, unknown],
        2,
        &["invalid result report"],
    );
}

#[test]
fn compare_runs_rejects_bad_projection_and_keeps_unknown_expectation_distinct() {
    let (dir, model) = expecting("expect found");
    let good = dir.path().join("good.json");
    let bad = dir.path().join("bad.json");
    let missing = dir.path().join("missing.model");
    let selector = ["--scenario", "S", "--property", "IsTrue", "--json-v1"];
    let checked = json_check(&[&["check", &model][..], &selector].concat(), 0);
    let failed = json_check(
        &[&["check", missing.to_str().unwrap()][..], &selector].concat(),
        2,
    );
    fs::write(&good, serde_json::to_vec(&checked).unwrap()).unwrap();
    fs::write(&bad, serde_json::to_vec(&failed).unwrap()).unwrap();
    let args = [
        "compare-runs",
        good.to_str().unwrap(),
        bad.to_str().unwrap(),
    ];
    let output = run(&args);
    assert_eq!(output.status.code(), Some(0), "{:?}", output.stderr);
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains("comparison=diagnostic before=found after=diagnostic"));
    assert!(!output.contains("changed=expectation"));

    for pointer in ["/request/options", "/result/selection/bindings"] {
        let mut malformed = checked.clone();
        *malformed.pointer_mut(pointer).unwrap() = serde_json::Value::Bool(true);
        fs::write(&bad, serde_json::to_vec(&malformed).unwrap()).unwrap();
        assert_run(&args, 2, &["invalid result report"]);
    }

    let mut batch = batch_json(&["check", &model, "--all"], 0);
    let invariant = batch["rows"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["query"]["kind"] == "invariant")
        .unwrap();
    invariant["result"]["verdict"] = serde_json::json!("instance-found");
    fs::write(&bad, serde_json::to_vec(&batch).unwrap()).unwrap();
    assert_run(&args, 2, &["verdict disagrees with query kind"]);
}

fn verdict_words(args: &[&str], code: i32) -> (String, String) {
    let legacy = run(args);
    let neutral = run(&[args, &["--verdict-words"]].concat());
    assert_eq!(legacy.status.code(), Some(code));
    assert_eq!(neutral.status.code(), legacy.status.code());
    assert_eq!(neutral.stderr, legacy.stderr);
    (
        String::from_utf8(legacy.stdout).unwrap(),
        String::from_utf8(neutral.stdout).unwrap(),
    )
}

#[test]
fn neutral_batch_words_keep_raw_verdicts_separate_from_expectations() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mixed.model");
    let source = EXPECTING
        .replace(
            "  scenario S {}",
            "  predicate Never = false\n  scenario S {}\n  scenario Other {}",
        )
        .replace(
            "EXPECT_REACH",
            "expect unreachable\n  check AlwaysFalse in Other\n  find reachable Never in S",
        );
    fs::write(&path, source).unwrap();
    let args = ["check", path.to_str().unwrap(), "--all"];
    let (legacy, neutral) = verdict_words(&args, 1);
    assert!(legacy.contains("FAILED     check AlwaysFalse in Other verdict=violation expect=none"));
    assert!(legacy.ends_with("queries=4 ok=1 failed=3 cutoff=0 errors=0 with_expect=2\n"));
    let rows: Vec<_> = neutral.lines().collect();
    assert!(rows[0].starts_with("verdict=violation check AlwaysFalse in S "));
    assert!(rows[0].ends_with("expect=violation judgement=met"));
    assert!(rows[1].starts_with("verdict=found find reachable IsTrue in S "));
    assert!(rows[1].ends_with("expect=unreachable judgement=unmet"));
    assert!(rows[2].starts_with("verdict=violation check AlwaysFalse in Other "));
    assert!(!rows[2].contains("expect="));
    assert!(rows[3].starts_with("verdict=unreachable find reachable Never in S "));
    assert!(!rows[3].contains("judgement="));
    assert_eq!(
        rows[4],
        "queries=4 exit_ok=1 exit_failed=3 exit_cutoff=0 exit_errors=0 with_expect=2"
    );

    let (_, neutral) = verdict_words(&[&args[..], &["--work-limit", "1"]].concat(), 3);
    let first = neutral.lines().next().unwrap();
    assert!(first.starts_with("verdict=cutoff "));
    assert!(first.ends_with("expect=violation judgement=unresolved"));
}

#[test]
fn neutral_batch_words_keep_publication_errors_and_diagnostics_separate() {
    let (temp, model) = expecting("expect found");
    let traces = temp.path().join("traces");
    fs::create_dir_all(traces.join("S-AlwaysFalse.trace.json")).unwrap();
    let (legacy, neutral) = verdict_words(
        &[
            "check",
            &model,
            "--all",
            "--trace-dir",
            traces.to_str().unwrap(),
        ],
        2,
    );
    assert!(legacy.contains("error      check AlwaysFalse in S verdict=violation"));
    let first = neutral.lines().next().unwrap();
    assert!(first.starts_with("verdict=violation check AlwaysFalse in S "));
    assert!(first.ends_with("expect=violation judgement=met publication=error"));
    assert!(neutral.contains("exit_errors=1"));

    let broken = EXPECTING
        .replace("EXPECT_REACH", "expect found\n  check Back in S")
        .replace(
            "  scenario S {}",
            "  temporal Back = always(IsTrue implies eventually(AlwaysFalse))\n  scenario S {}",
        );
    fs::write(&model, broken).unwrap();
    let (_, neutral) = verdict_words(&["check", &model, "--all"], 2);
    assert!(neutral.contains("\ndiagnostic check Back in S\n"));
}

#[test]
fn neutral_batch_words_reject_inapplicable_or_repeated_arguments() {
    let (_temp, model) = expecting("expect found");
    assert_run(
        &["check", &model, "--verdict-words"],
        2,
        &["--verdict-words requires --all"],
    );
    assert_run(
        &["check", &model, "--all", "--json-v1", "--verdict-words"],
        2,
        &["--verdict-words cannot be combined with --json-v1"],
    );
    assert_eq!(
        run(&[
            "check",
            &model,
            "--all",
            "--verdict-words",
            "--verdict-words"
        ])
        .status
        .code(),
        Some(2),
    );
}

#[test]
fn compare_scenarios_shows_inherited_changes_and_checks_each_configuration() {
    const MODEL: &str = "examples/copied-logbook/copied_logbook.model";
    let dir = tempfile::tempdir().unwrap();
    let args = [
        "compare",
        MODEL,
        "--property",
        "NoPageSkipped",
        "--scenario",
        "TwoOfThree",
        "--scenario",
        "TwoOfThreeLostPage",
        "--scenario",
        "TwoOfThreeOvertaken",
        "--scenario",
        "AllFaults",
        "--trace-dir",
        dir.path().to_str().unwrap(),
    ];
    let output = run(&args);
    assert_eq!(output.status.code(), Some(0), "{:?}", output.stderr);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("baseline=\"TwoOfThree\""));
    assert!(text.contains("binding question before=TwoCopies after=AnyCopy"));
    assert!(text.contains("binding messengerCanFail before=false after=true"));
    assert!(text.contains("binding messengersCanOvertake before=false after=true"));

    for (index, scenario) in [
        "TwoOfThree",
        "TwoOfThreeLostPage",
        "TwoOfThreeOvertaken",
        "AllFaults",
    ]
    .into_iter()
    .enumerate()
    {
        let ordinary = run(&[
            "check",
            MODEL,
            "--scenario",
            scenario,
            "--property",
            "NoPageSkipped",
        ]);
        assert_eq!(ordinary.status.code(), Some(0));
        let ordinary = String::from_utf8(ordinary.stdout).unwrap();
        let result = ordinary
            .lines()
            .find(|line| line.starts_with("verdict="))
            .unwrap();
        let (verdict_and_stats, _) = result.split_once(" named_edges=").unwrap();
        assert!(text.contains(&format!("scenario={scenario:?} {verdict_and_stats}")));
        if index != 0 {
            let trace = dir
                .path()
                .join(format!("{:02}-{scenario}.trace.json", index + 1));
            assert_run(
                &["replay", MODEL, trace.to_str().unwrap()],
                0,
                &[&format!("scenario={scenario}")],
            );
        }
    }
}

#[test]
fn compare_scenarios_separates_unbound_values_and_unavailable_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("scopes.model");
    fs::write(
        &model,
        "model Inputs {
        enum Policy { unbound, Fixed }
        const policy: Policy
        const enabled: Bool
        var value: Bool
        init { value == enabled }
        invariant Safe = true
        temporal Recovery = always(true implies eventually(value == enabled))
        scenario Open {}
        scenario Inherited extends Open {}
        scenario Fixed extends Open { bind enabled = true bind policy = unbound }
        check Safe in Open
        check Safe in Inherited
        check Safe in Fixed
        check Recovery in Open
        check Recovery in Fixed
    }",
    )
    .unwrap();
    let model = model.to_str().unwrap();
    let args = ["compare", model, "--property", "Safe", "--scenario"];
    assert_run(
        &[
            &args[..],
            &["Open", "--scenario", "Inherited", "--scenario", "Fixed"],
        ]
        .concat(),
        0,
        &[
            "binding enabled=<unbound>",
            "differences=none",
            "binding enabled before=<unbound> after=true",
            "binding policy before=<unbound> after=unbound",
        ],
    );
    assert_run(
        &[&args[..], &["Unknown", "--scenario", "Fixed"]].concat(),
        2,
        &[
            "inputs=unavailable",
            "scenario=\"Fixed\" verdict=holds",
            "differences=unavailable",
        ],
    );
    assert_run(
        &[
            &args[..],
            &["Open", "--scenario", "Fixed", "--work-limit", "0"],
        ]
        .concat(),
        3,
        &[
            "scenario=\"Fixed\" verdict=cutoff",
            "binding enabled before=<unbound> after=true",
        ],
    );
    assert_run(
        &[
            "compare",
            model,
            "--property",
            "Recovery",
            "--scenario",
            "Open",
            "--scenario",
            "Fixed",
        ],
        2,
        &[
            "temporal check with unbound constants requires a pinned instance",
            "binding enabled=<unbound>",
            "scenario=\"Fixed\" verdict=holds",
            "binding policy before=<unbound> after=unbound",
        ],
    );
}
