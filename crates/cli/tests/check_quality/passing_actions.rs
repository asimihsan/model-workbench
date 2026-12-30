use std::{fs, process::Command};

#[test]
fn batch_quality_identifies_actions_missing_from_passing_scenarios() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("garden.model");
    fs::write(
        &model,
        r#"model Garden {
  const shed: Bool
  const hailAllowed: Bool
  var tools: Bool
  var hailed: Bool
  var watered: Bool
  init { not tools and not hailed and not watered }
  action hailFalls() when hailAllowed and not hailed { hailed := true }
  action fetchTools() when shed and not tools { tools := true }
  action water() when tools and not hailed and not watered { watered := true }
  action idle() when not shed { watered := watered }
  action unavailable() when false { watered := watered }
  temporal BedIsWatered = always(not watered implies eventually(watered))
  scenario WithShed {
    bind shed = true
    bind hailAllowed = false
    assume Fetches: weak_fair(fetchTools())
    assume Waters: weak_fair(water())
  }
  scenario NoShed extends WithShed { bind shed = false bind hailAllowed = true }
  check BedIsWatered in WithShed expect holds
  check BedIsWatered in NoShed expect violation
}
"#,
    )
    .unwrap();
    let invoke = |extra: &[&str], code| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("check")
            .arg(&model)
            .args(["--all", "--quality"])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let complete = invoke(&[], 0);
    assert!(
        complete.contains("quality    BedIsWatered across selected scenarios"),
        "{complete}"
    );
    assert!(
        complete.contains("action hailFalls coverage=only_failing observed_failing_in=NoShed"),
        "{complete}"
    );
    assert!(
        complete.contains("action idle coverage=only_failing observed_failing_in=NoShed"),
        "{complete}"
    );
    assert!(
        complete
            .contains("action fetchTools coverage=observed_passing observed_passing_in=WithShed"),
        "{complete}"
    );
    assert!(
        complete.contains("action unavailable coverage=absent_from_passing"),
        "{complete}"
    );
    let cutoff = invoke(&["--work-limit", "0"], 3);
    assert!(
        cutoff.contains("quality    BedIsWatered across selected scenarios"),
        "{cutoff}"
    );
    assert!(!cutoff.contains("coverage=only_failing"), "{cutoff}");
    assert!(!cutoff.contains("coverage=absent_from_passing"), "{cutoff}");

    let partial = invoke(&["--work-limit", "200"], 3);
    for jobs in ["2", "4", "8"] {
        assert_eq!(
            invoke(&["--work-limit", "200", "--jobs", jobs], 3),
            partial,
            "mixed cutoff and completed result with {jobs} workers",
        );
    }
    assert!(
        partial.contains("BedIsWatered in WithShed verdict=cutoff"),
        "{partial}"
    );
    assert!(
        partial.contains("BedIsWatered in NoShed verdict=violation"),
        "{partial}"
    );
    assert!(
        partial.contains("action hailFalls coverage=unknown observed_failing_in=NoShed"),
        "{partial}"
    );
    assert!(!partial.contains("coverage=only_failing"), "{partial}");

    let single_scenario = invoke(&["--scenario", "WithShed"], 0);
    assert!(
        !single_scenario.contains("across selected scenarios"),
        "{single_scenario}"
    );

    let sparse = fs::read_to_string(&model).unwrap().replace(
        "  check BedIsWatered in WithShed expect holds",
        "  scenario Extra extends WithShed {}\n  invariant ToolsStartDry = not watered or tools\n  check ToolsStartDry in Extra expect holds\n  check BedIsWatered in WithShed expect holds",
    );
    fs::write(&model, sparse).unwrap();
    let implicit = invoke(&[], 0);
    let partial = invoke(
        &[
            "--scenario",
            "WithShed",
            "--scenario",
            "NoShed",
            "--scenario",
            "Extra",
            "--property",
            "BedIsWatered",
            "--property",
            "ToolsStartDry",
        ],
        0,
    );
    assert_eq!(
        implicit.split_once("\nqueries=").unwrap().0,
        partial.split_once("\nqueries=").unwrap().0,
        "both commands select the same checks",
    );
    assert_eq!(invoke(&["--jobs", "4"], 0), implicit);
    let selected_property = invoke(&["--property", "BedIsWatered"], 0);
    assert!(
        selected_property.contains("passing=1 unresolved=0 undeclared=0 scenarios=WithShed,NoShed"),
        "{selected_property}"
    );
    assert!(
        selected_property
            .contains("action hailFalls coverage=only_failing observed_failing_in=NoShed"),
        "{selected_property}"
    );
    assert!(
        partial
            .contains("BedIsWatered across selected scenarios passing=1 unresolved=1 undeclared=1"),
        "{partial}"
    );
    assert!(
        partial.contains("  undeclared checks in Extra"),
        "{partial}"
    );
    assert!(
        partial.contains("action hailFalls coverage=unknown observed_failing_in=NoShed"),
        "{partial}"
    );
    assert!(
        partial
            .contains("action fetchTools coverage=observed_passing observed_passing_in=WithShed"),
        "{partial}"
    );
    assert!(!partial.contains("coverage=only_failing"), "{partial}");
}
