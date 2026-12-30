use std::{fs, process::Command};

#[test]
fn single_check_reports_quality_without_changing_its_verdict_or_trace() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("quiet.model");
    let quiet = include_str!("../../workbench/tests/fixtures/quiet_check.model");
    fs::write(&model, quiet).unwrap();
    let invoke = |scenario: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .args(["--scenario", scenario, "--property", "Arrives"])
            .args(args)
            .output()
            .unwrap()
    };

    let review = invoke("NeverStarts", &["--quality"]);
    let ordinary = invoke("NeverStarts", &["--solver", "exhaustive"]);
    assert_eq!(review.status.code(), Some(0), "{review:?}");
    assert_eq!(ordinary.status, review.status);
    let observed = String::from_utf8(review.stdout).unwrap();
    assert!(observed.contains("Arrives in NeverStarts review: response 1 was never triggered"));
    assert_eq!(
        observed
            .lines()
            .filter(|line| !line.starts_with("quality")
                && !line.starts_with("  response")
                && !line.starts_with("  action"))
            .collect::<Vec<_>>(),
        String::from_utf8(ordinary.stdout)
            .unwrap()
            .lines()
            .collect::<Vec<_>>()
    );

    fs::write(
        &model,
        quiet.replace(
            "check Arrives in StartsWithoutRule expect violation",
            "check Arrives in StartsWithoutRule expect holds",
        ),
    )
    .unwrap();
    let ordinary_trace = directory.path().join("ordinary.json");
    let review_trace = directory.path().join("review.json");
    let ordinary = invoke(
        "StartsWithoutRule",
        &[
            "--solver",
            "exhaustive",
            "--trace",
            ordinary_trace.to_str().unwrap(),
        ],
    );
    let review = invoke(
        "StartsWithoutRule",
        &["--quality", "--trace", review_trace.to_str().unwrap()],
    );
    assert_eq!(ordinary.status.code(), Some(1), "{ordinary:?}");
    assert_eq!(review.status, ordinary.status, "{review:?}");
    assert_eq!(
        fs::read(&review_trace).unwrap(),
        fs::read(&ordinary_trace).unwrap()
    );

    let cutoff = invoke("NeverStarts", &["--quality", "--work-limit", "0"]);
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    let cutoff = String::from_utf8(cutoff.stdout).unwrap();
    assert!(cutoff.contains("trigger=unknown"));
    assert!(!cutoff.contains(" review:"));

    for (invalid, diagnostic) in [
        (&["--json"][..], "--quality requires exhaustive text output"),
        (
            &["--progress"],
            "--quality cannot be combined with --progress",
        ),
        (
            &["--instance", "missing.json"],
            "--quality cannot be combined with --instance",
        ),
        (&["--ad-hoc"], "--quality cannot be combined with --ad-hoc"),
        (
            &["--declared-or-ad-hoc"],
            "--quality cannot be combined with --declared-or-ad-hoc",
        ),
        (
            &["--solver", "auto"],
            "--quality requires exhaustive text output",
        ),
    ] {
        let output = invoke("NeverStarts", &[&["--quality"][..], invalid].concat());
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
    }

    let tail = quiet.trim_end().strip_suffix('}').unwrap();
    fs::write(&model, format!("{tail}  check Typo in NeverStarts\n}}")).unwrap();
    let review = invoke("NeverStarts", &["--quality"]);
    assert!(review.status.success(), "{review:?}");
    assert!(
        String::from_utf8(review.stdout)
            .unwrap()
            .contains("Arrives in NeverStarts review: response 1 was never triggered")
    );
}

#[test]
fn ordinary_batch_can_explain_a_holding_property_with_an_absent_trigger() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("quiet.model");
    fs::write(
        &model,
        include_str!("../../workbench/tests/fixtures/quiet_check.model"),
    )
    .unwrap();
    let invoke = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .arg("--all")
            .args(flags)
            .output()
            .unwrap()
    };
    let ordinary = invoke(&["--solver", "exhaustive"]);
    let observed = invoke(&["--quality"]);
    assert!(ordinary.status.success());
    assert!(
        observed.status.success(),
        "{:?}",
        String::from_utf8_lossy(&observed.stderr)
    );
    let ordinary = String::from_utf8(ordinary.stdout).unwrap();
    let observed = String::from_utf8(observed.stdout).unwrap();
    let verdicts: Vec<_> = observed
        .lines()
        .filter(|line| {
            !line.starts_with("quality")
                && !line.starts_with("  response")
                && !line.starts_with("  action")
        })
        .collect();
    assert_eq!(verdicts, ordinary.lines().collect::<Vec<_>>());
    assert!(observed.lines().any(|row| row.starts_with("quality")
        && row.contains(" in NeverStarts trigger=absent exhaustive=true")));
    assert!(
        observed.lines().any(|row| row.starts_with("quality")
            && row.contains(" in StartsWithoutRule trigger=observed"))
    );

    for scenario in ["NeverStarts", "NeverStartsWithoutRule"] {
        assert!(observed.lines().any(|row| row.contains(&format!(
            " in {scenario} review: response 1 was never triggered"
        ))));
    }
    assert!(!observed.contains(" in StartsWithoutRule review:"));

    assert_eq!(invoke(&["--quality", "--json"]).status.code(), Some(2));
    let cutoff = invoke(&["--quality", "--work-limit", "0"]);
    assert_eq!(cutoff.status.code(), Some(3));
    let cutoff = String::from_utf8(cutoff.stdout).unwrap();
    assert!(
        cutoff
            .lines()
            .any(|line| line.starts_with("quality") && line.contains("trigger=unknown"))
    );
    assert!(!cutoff.contains("trigger=absent"));
    assert!(!cutoff.contains(" review:"));
}

#[test]
fn ordinary_batch_identifies_the_unexercised_rollback_guarantee() {
    let source = include_str!("../../../examples/rollback/rollback.model");
    let broken = source.replacen("when queueCanTake", "when false and queueCanTake", 1);
    assert_ne!(broken, source);
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("rollback.model");
    let invoke = |source: &str, flags: &[&str]| {
        fs::write(&path, source).unwrap();
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .args(["check"])
            .arg(&path)
            .args(["--all", "--quality"])
            .args(flags)
            .output()
            .unwrap()
    };
    let render = |output: std::process::Output| String::from_utf8(output.stdout).unwrap();
    let broken_report = render(invoke(&broken, &[]));
    assert!(
        broken_report.lines().any(|row| {
            !row.starts_with("quality")
                && row.contains("ConvergedWhenQuiescent in fifo")
                && row.contains("holds")
        }),
        "{broken_report}"
    );
    if cfg!(not(feature = "branch-coverage")) {
        assert!(
            broken_report.contains("branches=unsupported"),
            "{broken_report}"
        );
        return;
    }
    let normal = render(invoke(source, &[]));
    assert!(
        normal.contains("action deliver status=changing"),
        "{normal}"
    );
    assert!(
        broken_report.contains("action deliver status=disabled named=0 changing=0"),
        "{broken_report}"
    );

    assert!(
        normal.contains("antecedent_false=observed antecedent_true=observed"),
        "{normal}"
    );
    assert!(
        broken_report.contains("antecedent_false=observed antecedent_true=absent"),
        "{broken_report}"
    );
    assert!(!normal.contains("ConvergedWhenQuiescent in fifo review:"));
    assert!(
        broken_report.contains(
            "ConvergedWhenQuiescent in fifo review: implication antecedent was never true",
        )
    );
    let cutoff = invoke(&broken, &["--work-limit", "0"]);
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    let cutoff = render(cutoff);
    assert!(
        cutoff.contains("antecedent_false=unknown antecedent_true=unknown"),
        "{cutoff}"
    );
    assert!(!cutoff.contains("=absent"), "{cutoff}");
    assert!(
        cutoff.contains("action deliver status=unknown named=0 changing=0"),
        "{cutoff}"
    );
    assert!(!cutoff.contains("status=disabled"), "{cutoff}");
    assert!(!cutoff.contains(" review:"), "{cutoff}");
}

#[cfg(feature = "branch-coverage")]
fn review_one(source: &str, scenario: &str, property: &str) -> (Option<i32>, String) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("review.model");
    fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&path)
        .args([
            "--all",
            "--quality",
            "--scenario",
            scenario,
            "--property",
            property,
        ])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (output.status.code(), text)
}

#[cfg(feature = "branch-coverage")]
#[test]
fn reviews_holding_guarantees_even_if_the_named_action_still_changes_state() {
    for (source, original, fault, scenario, property, activity) in [
        (
            include_str!("../../../examples/tombstone-repair/tombstone_repair.model"),
            "when committed == Original",
            "when false and committed == Original",
            "AcknowledgedCompaction",
            "NoResurrection",
            "action deleteKey status=disabled",
        ),
        (
            include_str!("../../../examples/retry-backlog/retry_backlog.model"),
            "completed := completed or head(queue) == Fresh",
            "completed := completed",
            "ReservedCapacity",
            "CompletionRequiresAdmission",
            "action serve status=changing",
        ),
    ] {
        assert_eq!(source.matches(original).count(), 1);
        let (exit, normal) = review_one(source, scenario, property);
        assert_eq!(exit, Some(0), "{normal}");
        assert!(normal.contains("antecedent_true=observed"), "{normal}");
        assert!(!normal.contains(" review:"), "{normal}");

        let broken = source.replace(original, fault);
        let (exit, fault_report) = review_one(&broken, scenario, property);
        assert_eq!(exit, Some(0), "{fault_report}");
        assert!(
            fault_report.contains("antecedent_true=absent"),
            "{fault_report}"
        );
        assert!(fault_report.contains(activity), "{fault_report}");
        assert!(
            fault_report.contains(&format!(
                "{property} in {scenario} review: implication antecedent was never true"
            )),
            "{fault_report}"
        );
    }
}

#[cfg(feature = "branch-coverage")]
#[test]
fn distinguishes_a_skipped_site_from_a_false_antecedent_and_empty_scope() {
    let source = r"
model Branches {
    var flag: Bool
    init { flag == false }
    invariant Safe = if flag then (flag implies true) else (flag implies true)
    scenario S {}
    check Safe in S
}";
    let (exit, report) = review_one(source, "S", "Safe");
    assert_eq!(exit, Some(0), "{report}");
    let expected = [
        "implication was never evaluated",
        "implication antecedent was never true",
    ];
    let spans = source.match_indices("flag implies true");
    for ((start, expression), explanation) in spans.zip(expected) {
        let end = start + expression.len();
        assert!(
            report.contains(&format!(
                "Safe in S review: {explanation} (bytes {start}..{end})"
            )),
            "{report}"
        );
    }
    let empty = source.replace("flag == false", "false");
    let (exit, report) = review_one(&empty, "S", "Safe");
    assert_eq!(exit, Some(2), "{report}");
    assert!(!report.contains(" review:"), "{report}");
}

#[cfg(feature = "branch-coverage")]
#[test]
fn an_unexercised_condition_does_not_clear_a_failed_verdict_expectation() {
    let source = include_str!("../../../examples/tombstone-repair/tombstone_repair.model");
    let blocked = source.replacen(
        "when committed == Original",
        "when false and committed == Original",
        1,
    );
    let (exit, report) = review_one(&blocked, "LocalCompaction", "NoResurrection");
    assert_eq!(exit, Some(1), "{report}");
    assert!(
        report.contains("NoResurrection in LocalCompaction review:"),
        "{report}"
    );
}

#[cfg(feature = "branch-coverage")]
#[test]
fn an_immediate_response_is_exercised_even_without_pending_work() {
    let source = r"
model Immediate {
    var ready: Bool
    init { ready }
    temporal Progress = always(ready implies eventually(ready))
    scenario S {}
    check Progress in S expect holds
}";
    let (exit, report) = review_one(source, "S", "Progress");
    assert_eq!(exit, Some(0), "{report}");
    assert!(
        report.contains("trigger=observed exhaustive=true"),
        "{report}"
    );
    assert!(
        report.contains("immediate=1 pending=0 pending_seeds=0"),
        "{report}"
    );
    assert!(!report.contains(" review:"), "{report}");
}

#[cfg(feature = "branch-coverage")]
#[test]
fn quality_names_an_untriggered_fair_lock_client_only_after_exhaustion() {
    let source = include_str!("../../../examples/fair-lock/coverage-controls.model");
    let (exit, partial) = review_one(source, "Strong", "AliceOnly");
    assert_eq!(exit, Some(0), "{partial}");
    assert!(
        partial.contains("response 1 trigger absent for Client.bob"),
        "{partial}"
    );
    assert!(!partial.contains("trigger absent for Client.alice"));
    let (exit, complete) = review_one(source, "Strong", "NoStarvation");
    assert_eq!(exit, Some(0), "{complete}");
    assert!(!complete.contains("trigger absent for"), "{complete}");
    let (exit, early) = review_one(source, "Weak", "AliceOnly");
    assert_eq!(exit, Some(0), "{early}");
    assert!(!early.contains("trigger absent for"), "{early}");
}

#[cfg(feature = "branch-coverage")]
#[test]
fn quality_bounds_atom_examples_and_does_not_mix_configurations() {
    let names = (0..20).map(|index| format!("P{index}")).collect::<Vec<_>>();
    let source = format!(
        "model TriggerSamples {{
            enum Person {{ {} }}
            const active: Person
            var ready: Bool
            init {{ ready }}
            temporal Responds = all p in Person:
                always((ready and p == active) implies eventually(ready))
            scenario Fixed {{ bind active = P19 }}
            scenario All {{}}
            check Responds in Fixed expect holds
            check Responds in All expect holds
        }}",
        names.join(", ")
    );
    let (exit, fixed) = review_one(&source, "Fixed", "Responds");
    assert_eq!(exit, Some(0), "{fixed}");
    assert!(fixed.contains("absent=19 immediate=1"));
    assert_eq!(fixed.matches("trigger absent for Person.").count(), 16);
    assert!(fixed.contains("trigger absent for Person.P0"));
    assert!(!fixed.contains("trigger absent for Person.P19"));

    let (exit, all) = review_one(&source, "All", "Responds");
    assert_eq!(exit, Some(0), "{all}");
    assert!(all.contains("absent=380 immediate=20"));
    assert!(!all.contains("trigger absent for"), "{all}");
}

#[cfg(feature = "branch-coverage")]
#[test]
fn startup_review_distinguishes_two_passing_repairs() {
    let source = include_str!("../../../site/docs/startup-pair.model");
    let guard = "when not (Api in running)";
    assert_eq!(source.matches(guard).count(), 1);
    for (condition, observed, activity) in [
        ("Database in running", "observed", "changing"),
        ("false", "absent", "disabled"),
    ] {
        let variant = source.replace(guard, &format!("{guard} and {condition}"));
        let (exit, text) = review_one(&variant, "Pair", "Ready");
        assert_eq!(exit, Some(0), "{text}");
        assert!(text.contains("Ready in Pair"), "{text}");
        assert!(
            text.contains(&format!("antecedent_true={observed}")),
            "{text}"
        );
        assert!(
            text.contains(&format!("action startApi status={activity}")),
            "{text}"
        );
        assert_eq!(
            text.contains("Ready in Pair review: implication antecedent was never true"),
            condition == "false",
            "{text}"
        );
        assert!(
            text.contains("action startDatabase status=changing"),
            "{text}"
        );
    }
}

#[cfg(feature = "branch-coverage")]
#[path = "check_quality/passing_actions.rs"]
mod passing_actions;
#[cfg(feature = "branch-coverage")]
#[path = "check_quality/pending_actions.rs"]
mod pending_actions;
