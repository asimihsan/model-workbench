use model_workbench::{
    DiagnosticKind, Outcome, Value, check, derive_rule_setting, encode_trace, prepare,
    replay_rule_setting,
};

const SOURCE: &str = r"
model Retry {
    const retry: Bool
    const audit: Bool
    const environment: Bool
    var sent: Bool
    init { sent == false }
    action send() when retry and environment and not sent { sent := true }
    invariant CanAudit = audit
    temporal EventuallySent = always(true implies eventually(sent))
    scenario Parent {
        bind retry = true
        bind audit = true
        bind environment = true
        assume Send: weak_fair(send())
    }
    scenario Enabled extends Parent {}
    scenario Disabled extends Parent { bind retry = false }
    scenario SensitivityVariant0 {}
    check EventuallySent in Enabled expect holds
}
// trailing comment
";

#[test]
fn inherited_removal_keeps_scope_environment_and_fairness_and_replays() {
    let original = prepare(SOURCE).unwrap();
    let baseline =
        derive_rule_setting(&original, "Enabled", &["EventuallySent", "CanAudit"], &[]).unwrap();
    let setting = derive_rule_setting(
        &original,
        "Enabled",
        &["EventuallySent", "CanAudit"],
        &["retry"],
    )
    .unwrap();
    let options = |property| {
        check(
            &setting.document,
            &setting.identity.derived_scenario,
            property,
            None,
        )
        .unwrap()
    };

    assert_eq!(setting.identity.derived_scenario, "SensitivityVariant1");
    assert_eq!(setting.identity.source_sha256, original.source_sha256());
    assert_ne!(
        setting.identity.source_sha256,
        setting.identity.derived_source_sha256
    );
    assert!(setting.source.ends_with("}\n// trailing comment\n"));
    assert_eq!(
        check(&baseline.document, "Enabled", "EventuallySent", None)
            .unwrap()
            .outcome,
        Outcome::Holds
    );
    assert_eq!(options("CanAudit").outcome, Outcome::Holds);
    let changed = options("EventuallySent");
    assert_eq!(changed.outcome, Outcome::Violation);
    assert!(changed.expectation.is_none());
    assert!(
        changed
            .selection
            .bindings
            .iter()
            .any(|binding| { binding.name == "environment" && binding.value == Value::Bool(true) })
    );
    let bytes = encode_trace(&changed).unwrap();
    let replayed = replay_rule_setting(&original, &setting.identity, &bytes, None).unwrap();
    assert_eq!(replayed.lasso, changed.lasso);
    assert_eq!(Some(replayed.witness), changed.witness);

    let other = prepare(&format!("{SOURCE}\n")).unwrap();
    let mut changed_identity = setting.identity.clone();
    changed_identity.removed = vec!["audit".to_owned()];
    for (document, identity) in [(&other, &setting.identity), (&original, &changed_identity)] {
        assert_eq!(
            replay_rule_setting(document, identity, &bytes, None)
                .unwrap_err()
                .kind,
            DiagnosticKind::InvalidReplay
        );
    }
}

#[test]
fn derived_recipe_is_canonical_and_validates_requested_rules() {
    let source = SOURCE.replace('\n', "\r\n");
    let document = prepare(&source).unwrap();
    let a = derive_rule_setting(
        &document,
        "Enabled",
        &["EventuallySent", "CanAudit"],
        &["retry", "audit"],
    )
    .unwrap();
    let b = derive_rule_setting(
        &document,
        "Enabled",
        &["CanAudit", "EventuallySent"],
        &["audit", "retry"],
    )
    .unwrap();
    assert_eq!(a.identity, b.identity);
    assert_eq!(a.source, b.source);
    assert!(!a.source.replace("\r\n", "").contains('\n'));
    for (scenario, rules) in [
        ("Disabled", &["retry"][..]),
        ("Enabled", &["retry", "retry"]),
        ("Enabled", &["missing"]),
        ("Enabled", &["retry } scenario Wrong {}"]),
        ("SensitivityVariant0", &["audit"]),
    ] {
        assert_eq!(
            derive_rule_setting(&document, scenario, &["EventuallySent"], rules)
                .unwrap_err()
                .kind,
            DiagnosticKind::Input
        );
    }
}

#[test]
fn refuses_removals_that_can_change_the_grounded_fairness_call() {
    let source = SOURCE
        .replace("send() when retry", "send(flag: Bool) when flag")
        .replace("weak_fair(send())", "weak_fair(send(retry))");
    let document = prepare(&source).unwrap();
    assert_eq!(
        derive_rule_setting(&document, "Enabled", &["EventuallySent"], &["retry"])
            .unwrap_err()
            .kind,
        DiagnosticKind::Unsupported
    );
    derive_rule_setting(&document, "Enabled", &["EventuallySent"], &["audit"]).unwrap();
}

#[test]
fn unrelated_query_with_invalid_expression_does_not_block_selected_checks() {
    let source = SOURCE.replace(
        "    check EventuallySent in Enabled expect holds",
        "    invariant Invalid = missingName\n    check Invalid in Disabled\n    check EventuallySent in Enabled expect holds",
    );
    let document = prepare(&source).unwrap();
    derive_rule_setting(&document, "Enabled", &["EventuallySent"], &["retry"]).unwrap();
}

#[test]
fn singles_keep_the_verdict_when_replay_budget_is_exhausted() {
    use model_workbench::{
        RuleSensitivityEvidence, RuleSensitivityOptions, check_rule_sensitivity,
    };

    let document = prepare(SOURCE).unwrap();
    let run = |total_work_limit, cell_work_limit| {
        check_rule_sensitivity(
            &document,
            "Enabled",
            &["EventuallySent", "CanAudit"],
            &["retry", "audit"],
            RuleSensitivityOptions {
                total_work_limit,
                cell_work_limit,
            },
        )
        .unwrap()
    };
    let full = run(5_000_000, 5_000_000);
    assert_eq!(full.rows.len(), 3);
    assert!(full.rows[0].identity.removed.is_empty());
    assert_eq!(full.rows[1].identity.removed, ["audit"]);
    assert_eq!(full.rows[2].identity.removed, ["retry"]);
    let expected = [
        [Outcome::Holds, Outcome::Holds],
        [Outcome::Violation, Outcome::Holds],
        [Outcome::Holds, Outcome::Violation],
    ];
    for (row, expected) in full.rows.iter().zip(expected) {
        for (cell, verdict) in row.cells.iter().zip(expected) {
            let checked = cell.check.as_ref().unwrap().result.as_ref().unwrap();
            assert_eq!(checked.outcome, verdict);
            if verdict == Outcome::Violation {
                let RuleSensitivityEvidence::Verified { trace, .. } = &cell.evidence else {
                    panic!("a completed comparison must preserve its trace");
                };
                replay_rule_setting(&document, &row.identity, trace, None).unwrap();
            }
        }
    }
    let RuleSensitivityEvidence::Verified { work, .. } = &full.rows[2].cells[1].evidence else {
        panic!("the final violation requires replay");
    };
    let interrupted = run(full.charged_work - *work, 5_000_000);
    let cell = &interrupted.rows[2].cells[1];
    assert_eq!(
        cell.check
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .outcome,
        Outcome::Violation
    );
    assert!(matches!(
        cell.evidence,
        RuleSensitivityEvidence::Incomplete { .. }
    ));

    let stopped = run(0, 5_000_000);
    assert_eq!(stopped.charged_work, 0);
    assert!(
        stopped
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .all(|cell| cell.check.is_none())
    );

    let bounded = run(5_000_000, 1);
    assert_eq!(
        bounded.rows[0].cells[0]
            .check
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .outcome,
        Outcome::Cutoff
    );
}
