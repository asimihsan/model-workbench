use std::fs;

use super::support::{assert_run, expecting, run};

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
        include_str!("../../../../examples/rollback/rollback.model"),
        "reorderable",
        "ConvergedWhenQuiescent",
        &[],
        4,
        4,
    );
    check_example_expectations(
        include_str!("../../../../examples/durable-inbox/durable_inbox.model"),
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
