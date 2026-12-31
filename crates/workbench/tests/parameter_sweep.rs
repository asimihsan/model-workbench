use std::num::NonZeroUsize;

use model_workbench::{
    Atom, DiagnosticKind, FaultActivation, Outcome, RuleSensitivityEvidence,
    RuleSensitivityExecution, RuleSensitivityOptions, RuleSensitivityReport, Value, check,
    derive_rule_setting, prepare, replay_rule_setting, sweep_rule_parameter,
    sweep_rule_parameter_with_jobs,
};
use proptest::prelude::*;

const SOURCE: &str = include_str!("../../../examples/packing-receipt/packing_receipt.model");
const GUARANTEES: &[&str] = &[
    "ReceiptAfterPacking",
    "BatchReceiptAfterPacking",
    "NeverAcceptStray",
];
const ACTIVATIONS: &[&str] = &["BatchNeverOpened"];

#[test]
fn sweep_matches_authored_cells_and_keeps_failures_distinct() {
    let source = prepare(SOURCE).unwrap();
    let report = sweep_rule_parameter(
        &source,
        &["MixedOne", "CleanOne"],
        GUARANTEES,
        ACTIVATIONS,
        "capacity",
        &["Three", "One", "Two"],
        RuleSensitivityOptions::default(),
    )
    .unwrap();
    assert_eq!(report.rows.len(), 6);
    for (row, (scenario, setting)) in report.rows.iter().zip([
        ("CleanOne", "One"),
        ("CleanOne", "Three"),
        ("CleanOne", "Two"),
        ("MixedOne", "One"),
        ("MixedOne", "Three"),
        ("MixedOne", "Two"),
    ]) {
        assert_eq!(row.identity.scenario, scenario);
        let parameter = row.identity.parameter.as_ref().unwrap();
        assert_eq!(parameter.name, "capacity");
        assert_eq!(parameter.value, Value::atom("Capacity", setting));
        for cell in &row.cells {
            let manual = scenario.replace("One", setting);
            let expected = check(&source, &manual, &cell.property, None).unwrap();
            let actual = cell.check.as_ref().unwrap().result.as_ref().unwrap();
            assert_eq!(actual.outcome, expected.outcome);
            assert_eq!(actual.selection.bindings, expected.selection.bindings);
            assert_eq!(actual.selection.scope, expected.selection.scope);
            let effective = row.effective.as_ref().unwrap();
            assert_eq!(effective.bindings, expected.selection.bindings);
            assert_eq!(effective.scope, expected.selection.scope);
            assert_eq!(actual.witness, expected.witness);
            if cell.property == "BatchNeverOpened" {
                assert_eq!(
                    cell.activation,
                    Some(if setting == "One" {
                        FaultActivation::Unexercised
                    } else {
                        FaultActivation::Exercised
                    }),
                );
            }
            if let RuleSensitivityEvidence::Verified { trace, .. } = &cell.evidence {
                let replayed = replay_rule_setting(&source, &row.identity, trace, None).unwrap();
                let last = replayed.witness.steps.last().unwrap();
                if scenario == "MixedOne" && setting == "Two" {
                    match cell.property.as_str() {
                        "ReceiptAfterPacking" => assert_eq!(last.action, "acceptStray"),
                        "BatchReceiptAfterPacking" => {
                            assert_eq!(last.action, "finishBatch");
                            assert!(last.destination.iter().any(|binding| {
                                binding.name == "secondPacked"
                                    && binding.value == Value::Bool(false)
                            }));
                        }
                        _ => {}
                    }
                }
                let mut tampered = row.identity.clone();
                tampered.parameter.as_mut().unwrap().value = Value::Atom(Atom {
                    sort: "OtherCapacity".into(),
                    name: setting.into(),
                });
                assert_eq!(
                    replay_rule_setting(&source, &tampered, trace, None)
                        .unwrap_err()
                        .kind,
                    DiagnosticKind::InvalidReplay,
                );
            } else {
                assert_eq!(actual.outcome, Outcome::Holds);
            }
        }
    }
}

#[test]
fn boolean_sweep_keeps_each_inherited_baseline_once_and_legacy_identity_shape() {
    let document = prepare(SOURCE).unwrap();
    let report = sweep_rule_parameter(
        &document,
        &["MixedOne", "CleanOne"],
        &["NeverAcceptStray"],
        &[],
        "allowStrayReceipt",
        &["true", "false"],
        RuleSensitivityOptions::default(),
    )
    .unwrap();
    assert_eq!(report.rows.len(), 4);
    for (row, (scenario, value, baseline)) in report.rows.iter().zip([
        ("CleanOne", false, true),
        ("CleanOne", true, false),
        ("MixedOne", true, true),
        ("MixedOne", false, false),
    ]) {
        assert_eq!(row.identity.scenario, scenario);
        assert_eq!(
            row.identity.parameter.as_ref().unwrap().value,
            Value::Bool(value)
        );
        assert_eq!(row.identity.derived_scenario == scenario, baseline);
    }
    let legacy = derive_rule_setting(
        &document,
        "MixedOne",
        &["NeverAcceptStray"],
        &["allowStrayReceipt"],
    )
    .unwrap();
    let legacy_json = serde_json::to_value(&legacy.identity).unwrap();
    assert_eq!(legacy_json["version"], 1);
    assert!(legacy_json.get("parameter").is_none());
    let decoded: model_workbench::RuleSettingIdentity =
        serde_json::from_value(legacy_json).unwrap();
    let recovered = model_workbench::recreate_rule_setting(&document, &decoded).unwrap();
    assert_eq!(recovered.source, legacy.source);
}

#[test]
fn sweep_rejects_invalid_values_types_and_fairness_even_at_zero_work() {
    let opts = RuleSensitivityOptions {
        total_work_limit: 0,
        ..Default::default()
    };
    let document = prepare(SOURCE).unwrap();
    for (constant, labels) in [
        ("capacity", &["Two", "Two"][..]),
        ("capacity", &["Two", "Four"]),
        ("capacity", &["Two } scenario Injected {}"]),
        ("allowStrayReceipt", &["false", "False"]),
        ("missingConstant", &["true"]),
    ] {
        assert!(
            sweep_rule_parameter(
                &document,
                &["CleanOne"],
                GUARANTEES,
                ACTIVATIONS,
                constant,
                labels,
                opts,
            )
            .is_err()
        );
    }
    let payload = SOURCE.replace("One, Two, Three", "One, Two, Three, Wrapped(Bool)");
    assert!(
        sweep_rule_parameter(
            &prepare(&payload).unwrap(),
            &["CleanOne"],
            GUARANTEES,
            ACTIVATIONS,
            "capacity",
            &["Two"],
            opts,
        )
        .is_err()
    );

    let signature = SOURCE
        .replace("enum Capacity { One, Two, Three }", "sig Capacity")
        .replace(
            "scenario CleanOne {",
            "scenario CleanOne { scope Capacity = {One, Two, Three}",
        );
    assert!(
        sweep_rule_parameter(
            &prepare(&signature).unwrap(),
            &["CleanOne"],
            GUARANTEES,
            ACTIVATIONS,
            "capacity",
            &["Two"],
            opts,
        )
        .is_err()
    );

    let unbound = SOURCE.replace("bind capacity = One ", "");
    assert!(
        sweep_rule_parameter(
            &prepare(&unbound).unwrap(),
            &["CleanOne"],
            GUARANTEES,
            ACTIVATIONS,
            "capacity",
            &["Two"],
            opts,
        )
        .is_err()
    );

    let fairness = r"
model Paths {
    enum Lane { A, B }
    const route: Lane
    var ready: Bool
    init { not ready }
    action deliver(lane: Lane) when not ready and lane == route { ready := true }
    temporal Progress = always((not ready) implies eventually(ready))
    scenario Parent { bind route = A assume weak_fair(deliver(route)) }
    scenario S extends Parent {}
    check Progress in S
}";
    for (argument, allowed) in [("route", false), ("A", true)] {
        let source = fairness.replace("deliver(route)", &format!("deliver({argument})"));
        let document = prepare(&source).unwrap();
        let outcome =
            sweep_rule_parameter(&document, &["S"], &["Progress"], &[], "route", &["B"], opts);
        if allowed {
            assert_eq!(outcome.unwrap().rows.len(), 2);
        } else {
            assert_eq!(outcome.unwrap_err().kind, DiagnosticKind::Unsupported);
        }
    }
}

fn charged(report: &RuleSensitivityReport) -> u64 {
    report
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .map(|cell| {
            cell.check.as_ref().map_or(0, |observed| observed.work)
                + match cell.evidence {
                    RuleSensitivityEvidence::Verified { work, .. } => work,
                    RuleSensitivityEvidence::Incomplete { reserved_work, .. } => reserved_work,
                    RuleSensitivityEvidence::NotApplicable => 0,
                }
        })
        .sum()
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::with_cases(20)
    })]

    #[test]
    fn sweep_budgets_cover_all_search_and_reserved_replay_work(
        total in 0u64..10_000,
        cell in 0u64..4_000,
        reverse in any::<bool>(),
        jobs in 1usize..=8,
    ) {
        let document = prepare(SOURCE).unwrap();
        let values = if reverse { ["Three", "One", "Two"] } else { ["One", "Two", "Three"] };
        let limits = RuleSensitivityOptions { total_work_limit: total, cell_work_limit: cell, pairs: false };
        let report = sweep_rule_parameter(
            &document, &["MixedOne"], GUARANTEES, ACTIVATIONS, "capacity", &values, limits,
        ).unwrap();
        let workers = sweep_rule_parameter_with_jobs(
            &document, &["MixedOne"], GUARANTEES, ACTIVATIONS, "capacity", &values,
            RuleSensitivityExecution {
                limits,
                jobs: NonZeroUsize::new(if cfg!(target_family = "wasm") { 1 } else { jobs }).unwrap(),
            },
        ).unwrap();
        // The report retains source identities, traces, diagnostics and each charged phase.
        prop_assert_eq!(format!("{workers:?}"), format!("{report:?}"));
        prop_assert_eq!(report.rows.len(), 3);
        prop_assert_eq!(report.charged_work, charged(&report));
        prop_assert!(report.charged_work <= total);
        for item in report.rows.iter().flat_map(|row| &row.cells) {
            let replay = match item.evidence {
                RuleSensitivityEvidence::Verified { work, .. } => work,
                RuleSensitivityEvidence::Incomplete { reserved_work, .. } => reserved_work,
                RuleSensitivityEvidence::NotApplicable => 0,
            };
            prop_assert!(item.check.as_ref().map_or(0, |check| check.work) + replay <= cell);
        }
    }
}

#[test]
#[cfg(not(target_family = "wasm"))]
fn final_replay_requires_its_last_unit_at_every_worker_count() {
    // All eight cells have the same search and replay costs. At the exact
    // limit every worker can run. One unit below it, the last replay cannot.
    let document = prepare(
        r"model Delivery {
        const audit: Bool
        var sent: Bool
        init { not sent }
        action send() when not sent { sent := true }
        invariant A = not sent
        invariant B = not sent
        invariant C = not sent
        invariant D = not sent
        scenario Base { bind audit = false }
        check A in Base
        check B in Base
        check C in Base
        check D in Base
    }",
    )
    .unwrap();
    let run = |jobs, total_work_limit, cell_work_limit| {
        sweep_rule_parameter_with_jobs(
            &document,
            &["Base"],
            &["A", "B", "C", "D"],
            &[],
            "audit",
            &["true"],
            RuleSensitivityExecution {
                limits: RuleSensitivityOptions {
                    total_work_limit,
                    cell_work_limit,
                    pairs: false,
                },
                jobs: NonZeroUsize::new(jobs).unwrap(),
            },
        )
        .unwrap()
    };
    let full = run(1, 100_000, 10_000);
    let costs: Vec<_> = full
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .map(|cell| {
            let RuleSensitivityEvidence::Verified { work, .. } = cell.evidence else {
                panic!("expected a replayed violation")
            };
            assert!(work > 0);
            cell.check.as_ref().unwrap().work + work
        })
        .collect();
    assert_eq!(costs.len(), 8);
    let cap = costs[0];
    assert_eq!(costs, [cap; 8]);
    let exact = 8 * cap;
    for total in [exact - 1, exact, exact + 1] {
        let reference = run(1, total, cap);
        assert_eq!(reference.charged_work, total.min(exact));
        let mut cells = reference.rows.iter().flat_map(|row| &row.cells);
        for _ in 0..7 {
            assert!(matches!(
                cells.next().unwrap().evidence,
                RuleSensitivityEvidence::Verified { .. }
            ));
        }
        let last = cells.next().unwrap();
        if total < exact {
            assert!(matches!(
                last.evidence,
                RuleSensitivityEvidence::Incomplete { .. }
            ));
        } else {
            assert!(matches!(
                last.evidence,
                RuleSensitivityEvidence::Verified { .. }
            ));
        }
        for jobs in 2..=8 {
            assert_eq!(
                format!("{:?}", run(jobs, total, cap)),
                format!("{reference:?}"),
                "jobs={jobs}, total={total}"
            );
        }
    }
}
