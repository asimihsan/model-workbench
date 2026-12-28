use model_workbench::{
    Binding, DiagnosticKind, GroundedAction, QualityFinding, QualityProbe, STUTTER_ACTION, Value,
    check, encode_trace, inspect_quality, prepare,
};

const MODEL: &str = r"
model Events {
  var done: Bool
  init { not done }
  action noop() when true { done := done }
  action recordFlag(flag: Bool) when flag { done := true }
  temporal Progress = always(not done implies eventually(done))
  scenario S {}
  check Progress in S
}
";

fn event(name: &str) -> GroundedAction {
    GroundedAction {
        name: name.into(),
        arguments: vec![],
    }
}

#[test]
fn required_events_use_recorded_labels_and_count_named_noops() {
    let document = prepare(MODEL).unwrap();
    let mut report = check(&document, "S", "Progress", None).unwrap();
    assert_eq!(report.witness.as_ref().unwrap().steps.len(), 1);
    for (label, finding, position) in [
        (STUTTER_ACTION, QualityFinding::WitnessEventsMissing, None),
        ("noop", QualityFinding::WitnessRequirementsMet, Some(1)),
    ] {
        report.witness.as_mut().unwrap().steps[0].action = label.into();
        let bytes = encode_trace(&report).unwrap();
        let observed = inspect_quality(
            &document,
            "S",
            "Progress",
            None,
            QualityProbe::Witness {
                trace: &bytes,
                required: &[event("noop")],
            },
            None,
        )
        .unwrap();
        assert_eq!(observed.finding, finding);
        assert!(observed.diagnostic.is_none());
        let witness = observed.witness.unwrap();
        assert!(witness.complete);
        assert_eq!(witness.events[0].first_call, position);
    }
}

#[test]
fn incorrect_argument_sort_and_failed_replay_do_not_become_missing_events() {
    let document = prepare(MODEL).unwrap();
    let report = check(&document, "S", "Progress", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    let wrong = GroundedAction {
        name: "recordFlag".into(),
        arguments: vec![Binding {
            name: "flag".into(),
            value: Value::Nat(0),
        }],
    };
    let observed = inspect_quality(
        &document,
        "S",
        "Progress",
        None,
        QualityProbe::Witness {
            trace: &bytes,
            required: &[wrong],
        },
        None,
    )
    .unwrap();
    assert_eq!(observed.finding, QualityFinding::Unknown);
    assert_eq!(observed.diagnostic.unwrap().kind, DiagnosticKind::Input);
    assert!(observed.witness.is_none());
    assert!(!observed.work_is_lower_bound);

    let invalid = inspect_quality(
        &document,
        "S",
        "Progress",
        None,
        QualityProbe::Witness {
            trace: b"{}",
            required: &[event("noop")],
        },
        None,
    )
    .unwrap();
    assert_eq!(invalid.finding, QualityFinding::Unknown);
    assert_eq!(
        invalid.diagnostic.unwrap().kind,
        DiagnosticKind::InvalidReplay
    );
    assert!(invalid.work_is_lower_bound);
}

#[test]
fn cutoff_before_the_event_scan_finishes_does_not_establish_absence() {
    let document = prepare(MODEL).unwrap();
    let report = check(&document, "S", "Progress", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    let run = |limit| {
        inspect_quality(
            &document,
            "S",
            "Progress",
            None,
            QualityProbe::Witness {
                trace: &bytes,
                required: &[event("noop")],
            },
            limit,
        )
        .unwrap()
    };
    let full = run(None);
    assert!(full.work < 1_000);
    let mut stopped_after_replay = false;
    for budget in 0..full.work {
        let partial = run(Some(budget));
        assert_eq!(partial.finding, QualityFinding::Unknown);
        assert_eq!(partial.diagnostic.unwrap().kind, DiagnosticKind::Cutoff);
        assert!(partial.work <= budget);
        if let Some(witness) = partial.witness {
            assert!(!witness.complete);
            stopped_after_replay = true;
        }
    }
    assert!(stopped_after_replay);
    assert_eq!(run(Some(full.work)).finding, full.finding);
}

#[test]
fn a_missing_initial_state_does_not_establish_trigger_absence() {
    let document = prepare(&MODEL.replace("init { not done }", "init { false }")).unwrap();
    let observed = inspect_quality(
        &document,
        "S",
        "Progress",
        None,
        QualityProbe::Trigger,
        None,
    )
    .unwrap();
    assert_eq!(observed.finding, QualityFinding::Unknown);
    assert_eq!(
        observed.diagnostic.unwrap().kind,
        DiagnosticKind::NoInitialState
    );
}

#[test]
fn mixed_and_empty_binding_sets_do_not_claim_trigger_absence() {
    let document = prepare(
        r"
model BindingCoverage {
  sig Client
  var ready: Bool
  init { ready }
  temporal Mixed = all c in Client: always((c == alice) implies eventually(ready))
  temporal Empty = all c in Client: always(true implies eventually(ready))
  scenario Two { scope Client = {alice, bob} }
  scenario Zero { scope Client = exactly 0 }
  check Mixed in Two
  check Empty in Zero
}",
    )
    .unwrap();
    let run = |scenario, property| {
        inspect_quality(
            &document,
            scenario,
            property,
            None,
            QualityProbe::Trigger,
            None,
        )
        .unwrap()
    };
    let mixed = run("Two", "Mixed");
    assert_eq!(mixed.finding, QualityFinding::TriggerPresent);
    let model_workbench::TriggerCoverage::Observed { scans, .. } =
        mixed.check.unwrap().trigger_coverage
    else {
        panic!("missing trigger scan");
    };
    assert!(scans.exhaustive);
    assert_eq!(scans.responses[0].immediate, 1);
    assert_eq!(scans.responses[0].no_trigger, 1);
    let empty = run("Zero", "Empty");
    assert!(empty.diagnostic.is_none());
    assert_eq!(empty.finding, QualityFinding::Unknown);
}

#[test]
fn a_valid_foreign_scenario_trace_is_a_charged_identity_mismatch() {
    let source = MODEL.replace(
        "check Progress in S",
        "check Progress in S\n  scenario T extends S {}\n  check Progress in T",
    );
    let document = prepare(&source).unwrap();
    let bytes = encode_trace(&check(&document, "S", "Progress", None).unwrap()).unwrap();
    let report = inspect_quality(
        &document,
        "T",
        "Progress",
        None,
        QualityProbe::Witness {
            trace: &bytes,
            required: &[event("noop")],
        },
        None,
    )
    .unwrap();
    assert_eq!(report.finding, QualityFinding::Unknown);
    assert_eq!(
        report.diagnostic.unwrap().kind,
        DiagnosticKind::InvalidReplay
    );
    assert!(report.work > 0 && !report.work_is_lower_bound);
}

#[test]
fn action_activity_proves_changes_early_but_needs_exhaustion_for_absence() {
    use model_workbench::ActionActivityFinding::{Changing, Disabled, EnabledNoChange, Unknown};
    let document = prepare(
        r"
        model Buttons {
            var bit: Bool
            init { not bit }
            action noop() when true { bit := bit }
            action disabled() when false { bit := bit }
            action flip() when true { bit := not bit }
            action assign(v: Bool) when true { bit := v }
            action choose() where { true }
            invariant Valid = true
            scenario S {}
            check Valid in S
        }
        ",
    )
    .unwrap();
    let run = |work_limit| {
        inspect_quality(
            &document,
            "S",
            "Valid",
            None,
            QualityProbe::Actions,
            work_limit,
        )
        .unwrap()
    };
    let full = run(None);
    assert!(full.diagnostic.is_none());
    let activity = full.action_activity.unwrap();
    assert!(activity.exhaustive);
    assert_eq!(activity.initialized_instances, 1);
    let rows: Vec<_> = activity
        .rows
        .iter()
        .map(|row| (row.action.as_str(), row.named, row.changing, row.finding))
        .collect();
    assert_eq!(
        rows,
        [
            ("noop", 2, 0, EnabledNoChange),
            ("disabled", 0, 0, Disabled),
            ("flip", 2, 2, Changing),
            ("assign", 4, 2, Changing),
            ("choose", 4, 2, Changing),
        ]
    );

    for limit in 0..full.work {
        let partial = run(Some(limit));
        let activity = partial.action_activity.unwrap();
        assert!(!activity.exhaustive);
        assert_eq!(partial.diagnostic.unwrap().kind, DiagnosticKind::Cutoff);
        assert_eq!(activity.rows.len(), rows.len());
        for (row, (name, named, changing, _)) in activity.rows.iter().zip(&rows) {
            assert_eq!(row.action, *name);
            assert!(row.named <= *named && row.changing <= *changing);
            assert_eq!(
                row.finding,
                if row.changing != 0 { Changing } else { Unknown }
            );
        }
    }
}

#[test]
fn action_activity_without_initial_states_keeps_absence_unknown() {
    let document = prepare(
        r"
        model NoStart {
          var bit: Bool
          init { false }
          action flip() when true { bit := not bit }
          temporal Progress = always(not bit implies eventually(bit))
          scenario S {}
          check Progress in S
        }
        ",
    )
    .unwrap();
    let report = inspect_quality(
        &document,
        "S",
        "Progress",
        None,
        QualityProbe::Actions,
        None,
    )
    .unwrap();
    assert_eq!(
        report.diagnostic.unwrap().kind,
        DiagnosticKind::NoInitialState
    );
    let activity = report.action_activity.unwrap();
    assert!(!activity.exhaustive);
    assert_eq!(activity.initialized_instances, 0);
    assert_eq!(activity.rows.len(), 1);
    assert_eq!(
        activity.rows[0].finding,
        model_workbench::ActionActivityFinding::Unknown
    );
}

#[test]
fn action_activity_respects_pinned_policy_and_meters_binding_decode() {
    use model_workbench::{ActionActivityFinding, Instance};

    let document = prepare(
        r"
        model Switch {
          const enabled: Bool
          var bit: Bool
          init { not bit }
          action flip() when enabled { bit := not bit }
          invariant Valid = true
          scenario Free {}
          scenario Fixed { bind enabled = true }
          check Valid in Free
          check Valid in Fixed
        }
        ",
    )
    .unwrap();
    let pin = |enabled| Instance {
        scope: Default::default(),
        bindings: vec![Binding {
            name: "enabled".into(),
            value: Value::Bool(enabled),
        }],
    };
    let run = |scenario: &str, instance: &Instance, work_limit| {
        inspect_quality(
            &document,
            scenario,
            "Valid",
            Some(instance),
            QualityProbe::Actions,
            work_limit,
        )
        .unwrap()
    };
    for (enabled, finding, count) in [
        (false, ActionActivityFinding::Disabled, 0),
        (true, ActionActivityFinding::Changing, 2),
    ] {
        let report = run("Free", &pin(enabled), None);
        assert!(report.diagnostic.is_none());
        let activity = report.action_activity.unwrap();
        assert!(activity.exhaustive);
        assert_eq!(activity.initialized_instances, 1);
        assert_eq!(activity.rows.len(), 1);
        assert_eq!(activity.rows[0].finding, finding);
        assert_eq!(activity.rows[0].named, count);
        assert_eq!(activity.rows[0].changing, count);
    }
    for limit in 0..2 {
        let report = run("Free", &pin(true), Some(limit));
        assert_eq!(report.diagnostic.unwrap().kind, DiagnosticKind::Cutoff);
        assert_eq!(report.work, limit);
        assert!(report.action_activity.is_none());
    }
    let conflict = run("Fixed", &pin(false), None);
    assert_eq!(conflict.diagnostic.unwrap().kind, DiagnosticKind::Input);
    assert!(!conflict.action_activity.unwrap().exhaustive);

    let mut wrong_scope = pin(true);
    wrong_scope.scope.insert("Extra".into(), vec!["a".into()]);
    let report = run("Free", &wrong_scope, Some(0));
    assert_eq!(report.diagnostic.unwrap().kind, DiagnosticKind::Input);
    assert_eq!(report.work, 0);
    assert!(report.action_activity.is_none());
}

#[cfg(feature = "branch-observation-study")]
#[test]
fn ordinary_temporal_quality_distinguishes_noop_disabled_and_cutoff() {
    use model_workbench::ActionActivityFinding::{Changing, Disabled, EnabledNoChange, Unknown};
    use model_workbench::{
        CheckOptions, Outcome, check_with_options, check_with_quality_coverage, describe,
    };

    let document = prepare(
        r"
        model Buttons {
            var bit: Bool
            init { not bit }
            action noop() when true { bit := bit }
            action disabled() when false { bit := bit }
            action flip() when true { bit := not bit }
            temporal Immediate = always(bit implies eventually(bit))
            temporal Unmet = always(bit implies eventually(false))
            scenario S {}
            check Immediate in S
            check Unmet in S
        }
        ",
    )
    .unwrap();
    let inventory = describe(&document).unwrap();
    for query in inventory.queries {
        let options = CheckOptions::default();
        let baseline =
            check_with_options(&document, &query.scenario, &query.property, &options).unwrap();
        let full = check_with_quality_coverage(&document, &query, &options);
        let activity = full.actions.unwrap();
        let verdict = if query.property == "Immediate" {
            Outcome::Holds
        } else {
            Outcome::Violation
        };
        assert_eq!(full.check.result.as_ref().unwrap().outcome, verdict);
        assert_eq!(full.check.result.as_ref().unwrap().stats, baseline.stats);
        assert_eq!(full.check.work, baseline.stats.work);
        assert_eq!(activity.exhaustive, verdict == Outcome::Holds);
        let findings: Vec<_> = activity.rows.iter().map(|row| row.finding).collect();
        assert_eq!(
            findings,
            if activity.exhaustive {
                [EnabledNoChange, Disabled, Changing]
            } else {
                [Unknown, Unknown, Changing]
            }
        );
        let partial = check_with_quality_coverage(
            &document,
            &query,
            &CheckOptions {
                work_limit: Some(baseline.stats.work - 1),
                ..options
            },
        );
        assert_eq!(partial.check.result.unwrap().outcome, Outcome::Cutoff);
        assert!(
            partial
                .actions
                .unwrap()
                .rows
                .iter()
                .all(|row| { matches!(row.finding, Unknown | Changing) })
        );
    }
}
