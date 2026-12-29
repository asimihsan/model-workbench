use model_workbench::{
    Atom, Binding, DiagnosticKind, Instance, MaximumResponseCost, Outcome, ResponseOperationCost,
    ResponseOperationOptions, Value, analyze_response_operations, check, prepare,
};

const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");

const DISPATCH: &str = r#"
model Dispatch {
  const ready: Bool
  const legal: Bool
  var waiting: Bool
  var done: Bool
  fact Legal = legal
  init { waiting and not done }
  action dispatch() when waiting and ready { done := true waiting := false }
  temporal Completed = always(waiting implies eventually(done))
  temporal Idle = always(not waiting implies eventually(done))
  scenario Free {}
  scenario Blocked { bind ready = false bind legal = true }
  scenario Enabled { bind ready = true bind legal = true }
  scenario Empty { bind ready = false bind legal = false }
  check Completed in Free
  check Completed in Blocked
  check Completed in Enabled
  check Completed in Empty
  check Idle in Blocked
}
"#;

#[test]
fn fair_lock_progress_and_finite_path_cost_are_distinct() {
    let document = prepare(FAIR_LOCK).unwrap();
    let alice = [Binding {
        name: "c".into(),
        value: Value::Atom(Atom {
            sort: "Client".into(),
            name: "alice".into(),
        }),
    }];
    let options = ResponseOperationOptions {
        grounding: &alice,
        actions: &["acquire"],
        ..Default::default()
    };
    for (scenario, outcome) in [("Weak", Outcome::Violation), ("Strong", Outcome::Holds)] {
        assert_eq!(
            check(&document, scenario, "NoStarvation", None)
                .unwrap()
                .outcome,
            outcome
        );
        let report =
            analyze_response_operations(&document, scenario, "NoStarvation", &options).unwrap();
        assert_eq!(report.model, "FairLock");
        assert_eq!(report.scenario, scenario);
        assert_eq!(report.property, "NoStarvation");
        assert_eq!(report.grounding, alice);
        assert_eq!(report.actions, ["acquire"]);
        assert_eq!(
            report.cost,
            ResponseOperationCost::Discharges {
                minimum: 1,
                maximum: MaximumResponseCost::Unbounded,
            }
        );
        let exact = ResponseOperationOptions {
            work_limit: Some(report.work),
            ..options
        };
        assert_eq!(
            analyze_response_operations(&document, scenario, "NoStarvation", &exact)
                .unwrap()
                .cost,
            report.cost
        );
        let short = ResponseOperationOptions {
            work_limit: Some(report.work - 1),
            ..options
        };
        assert_eq!(
            analyze_response_operations(&document, scenario, "NoStarvation", &short)
                .unwrap_err()
                .kind,
            DiagnosticKind::Cutoff
        );
    }
}

#[test]
fn fixed_and_pinned_instances_preserve_distinct_outcomes() {
    let document = prepare(DISPATCH).unwrap();
    let options = ResponseOperationOptions {
        actions: &["dispatch"],
        ..Default::default()
    };
    let result = |scenario, property, options: &ResponseOperationOptions<'_>| {
        analyze_response_operations(&document, scenario, property, options)
    };
    assert_eq!(
        result("Blocked", "Completed", &options).unwrap().cost,
        ResponseOperationCost::NoDischarge
    );
    assert_eq!(
        result("Blocked", "Idle", &options).unwrap().cost,
        ResponseOperationCost::NoTrigger
    );
    assert_eq!(
        result("Empty", "Completed", &options).unwrap_err().kind,
        DiagnosticKind::NoInstance
    );
    let fixed = result("Enabled", "Completed", &options).unwrap();
    assert_eq!(
        fixed.cost,
        ResponseOperationCost::Discharges {
            minimum: 1,
            maximum: MaximumResponseCost::Finite(1)
        }
    );
    assert_eq!(
        result("Free", "Completed", &options).unwrap_err().kind,
        DiagnosticKind::Input
    );
    let pinned = ResponseOperationOptions {
        instance: Some(&fixed.instance),
        ..options
    };
    let report = result("Free", "Completed", &pinned).unwrap();
    assert_eq!(report.instance, fixed.instance);
    assert_eq!(report.cost, fixed.cost);
    assert_eq!(
        result("Blocked", "Completed", &pinned).unwrap_err().kind,
        DiagnosticKind::Input
    );
    let instance = Instance {
        scope: [("Other".into(), vec!["x".into()])].into(),
        ..fixed.instance.clone()
    };
    assert_eq!(
        result(
            "Free",
            "Completed",
            &ResponseOperationOptions {
                instance: Some(&instance),
                ..options
            }
        )
        .unwrap_err()
        .kind,
        DiagnosticKind::Input
    );
    assert_eq!(
        result("Enabled", "Completed", &ResponseOperationOptions::default())
            .unwrap()
            .cost,
        ResponseOperationCost::Discharges {
            minimum: 0,
            maximum: MaximumResponseCost::Finite(0)
        }
    );
}

#[test]
fn action_and_grounding_errors_cannot_be_interpreted_as_zero_cost() {
    let document = prepare(FAIR_LOCK).unwrap();
    let grounding = [Binding {
        name: "c".into(),
        value: Value::Atom(Atom {
            sort: "Client".into(),
            name: "bob".into(),
        }),
    }];
    let options = ResponseOperationOptions {
        grounding: &grounding,
        ..Default::default()
    };
    for actions in [&["other"][..], &["acquire", "acquire"][..]] {
        assert_eq!(
            analyze_response_operations(
                &document,
                "Strong",
                "NoStarvation",
                &ResponseOperationOptions { actions, ..options },
            )
            .unwrap_err()
            .kind,
            DiagnosticKind::Input
        );
    }
    assert_eq!(
        analyze_response_operations(
            &document,
            "Strong",
            "NoStarvation",
            &ResponseOperationOptions::default()
        )
        .unwrap_err()
        .kind,
        DiagnosticKind::Input
    );
    assert_eq!(
        analyze_response_operations(&document, "Strong", "MutualExclusion", &options)
            .unwrap_err()
            .kind,
        DiagnosticKind::Unsupported
    );
}

#[test]
fn every_fair_lock_action_subset_agrees_with_the_two_client_schedule() {
    let document = prepare(FAIR_LOCK).unwrap();
    let names = ["request", "acquire", "release"];
    for client in ["alice", "bob"] {
        let grounding = [Binding {
            name: "c".into(),
            value: Value::Atom(Atom {
                sort: "Client".into(),
                name: client.into(),
            }),
        }];
        for mask in 0..1 << names.len() {
            let actions: Vec<_> = names
                .into_iter()
                .enumerate()
                .filter_map(|(index, name)| (mask & (1 << index) != 0).then_some(name))
                .collect();
            let report = analyze_response_operations(
                &document,
                "Strong",
                "NoStarvation",
                &ResponseOperationOptions {
                    grounding: &grounding,
                    actions: &actions,
                    ..Default::default()
                },
            )
            .unwrap();
            // The waiter can acquire next. Otherwise the other client can
            // repeat all three operations any finite number of times first.
            let minimum = u64::from(actions.contains(&"acquire"));
            let maximum = if actions.is_empty() {
                MaximumResponseCost::Finite(0)
            } else {
                MaximumResponseCost::Unbounded
            };
            assert_eq!(report.actions, actions);
            assert_eq!(report.grounding, grounding);
            assert_eq!(
                report.cost,
                ResponseOperationCost::Discharges { minimum, maximum },
                "{client} with {actions:?}",
            );
        }
    }
}

#[test]
fn grounded_identity_is_preserved_when_only_one_client_can_acquire() {
    let model = include_str!("../../../examples/fair-lock/coverage-controls.model");
    let document = prepare(model).unwrap();
    for (client, expected) in [
        (
            "alice",
            ResponseOperationCost::Discharges {
                minimum: 1,
                maximum: MaximumResponseCost::Finite(1),
            },
        ),
        ("bob", ResponseOperationCost::NoDischarge),
    ] {
        let grounding = [Binding {
            name: "c".into(),
            value: Value::Atom(Atom {
                sort: "Client".into(),
                name: client.into(),
            }),
        }];
        let options = ResponseOperationOptions {
            grounding: &grounding,
            actions: &["acquire"],
            ..Default::default()
        };
        let report =
            analyze_response_operations(&document, "BobBlocked", "NoStarvation", &options).unwrap();
        assert_eq!(report.cost, expected, "{client}");
        assert_eq!(report.grounding, grounding);
    }
    let wrong_sort = [Binding {
        name: "c".into(),
        value: Value::Atom(Atom {
            sort: "Phase".into(),
            name: "Idle".into(),
        }),
    }];
    let error = analyze_response_operations(
        &document,
        "BobBlocked",
        "NoStarvation",
        &ResponseOperationOptions {
            grounding: &wrong_sort,
            actions: &["acquire"],
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
}
