// SPDX-License-Identifier: MPL-2.0
use model_workbench::{
    OrdinaryReason, Outcome, SafetyGoal, SafetySelection, check, encode_trace, prepare, replay,
    study_safety_selection,
};

fn compare(source: &str, scenario: &str, property: &str) -> u64 {
    let doc = prepare(source).unwrap();
    let complete = check(&doc, scenario, property, Some(100_000)).unwrap();
    assert_ne!(complete.outcome, Outcome::Cutoff);
    let cost = complete.stats.work;
    for limit in [0, cost - 1, cost, cost + 1] {
        let expected = check(&doc, scenario, property, Some(limit)).unwrap();
        let selected =
            study_safety_selection(&doc, scenario, property, limit, SafetyGoal::Verdict).unwrap();
        let SafetySelection::Ordinary {
            reason: OrdinaryReason::SmallLayout,
            discovery_work: 0,
            report,
        } = selected
        else {
            panic!("planning displaced ordinary search at {limit}: {selected:?}")
        };
        assert_eq!(report.outcome, expected.outcome);
        assert_eq!(report.stats.work, expected.stats.work);
        assert_eq!(report.stats.states, expected.stats.states);
        assert_eq!(report.stats.named_edges, expected.stats.named_edges);
        if expected.outcome == Outcome::Violation {
            let trace = encode_trace(&report).unwrap();
            assert_eq!(trace, encode_trace(&expected).unwrap());
            replay(&doc, &trace, Some(100_000)).unwrap();
        }
    }
    cost
}

#[test]
fn approval_preserves_the_first_review_and_receipt_at_the_labeled_limit() {
    let source = include_str!("../../../../examples/approval-recording/approval_recording.model");
    for (property, cost) in [
        ("NeverFirst", 160),
        ("NoReceipt", 438),
        ("RecordedMatchesEndorsement", 1411),
    ] {
        assert_eq!(compare(source, "Review", property), cost);
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]
    #[test]
    fn spare_identities_keep_the_original_witness_and_budget(
        (width,bits) in proptest::prop_oneof![(2..=2usize,0..=3usize),(3..=3usize,0..=1usize)], fail in proptest::bool::ANY,
    ) {
        let source = assignment(width,bits,fail);
        compare(&source,"Run","Safe");
    }
}

fn assignment(width: usize, bits: usize, fail: bool) -> String {
    let names = (0..width)
        .map(|i| format!("User{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let vars = (0..bits)
        .map(|i| format!("var b{i}: Bool "))
        .collect::<String>();
    let init = (0..bits)
        .map(|i| format!(" and not b{i}"))
        .collect::<String>();
    let actions = (0..bits)
        .map(|i| format!("action flip{i}() when not b{i} {{ b{i} := true }} "))
        .collect::<String>();
    let condition = if fail {
        "owner == User0"
    } else {
        "owner == owner"
    };
    format!(
        "model Assignment {{
            enum User {{ {names} }}
            var owner: User {vars}
            init {{ owner == User0 {init} }}
            action assign(u: User) when owner == User0 {{ owner := u }}
            {actions}
            invariant Safe = {condition}
            scenario Run {{}}
            check Safe in Run
        }}"
    )
}

#[test]
fn small_layout_can_still_need_interchangeable_owners() {
    use model_workbench::{ClassDiscovery, study_discovered_classes};
    for (width, bits, cost, labeled) in [
        (16, 3, 3793, 21090),
        (4, 2, 779, 999),
        (3, 2, 611, 671),
        (3, 3, 777, 1538),
    ] {
        let doc = prepare(&assignment(width, bits, false)).unwrap();
        assert_eq!(
            check(&doc, "Run", "Safe", Some(cost)).unwrap().outcome,
            Outcome::Cutoff
        );
        let ordinary = check(&doc, "Run", "Safe", Some(labeled)).unwrap();
        assert_eq!(ordinary.outcome, Outcome::Holds);
        assert_eq!(ordinary.stats.work, labeled);
        for limit in [cost - 1, cost] {
            let expected = if limit == cost {
                Outcome::Holds
            } else {
                Outcome::Cutoff
            };
            let ClassDiscovery::Attempt {
                check: explicit, ..
            } = study_discovered_classes(&doc, "Run", "Safe", limit).unwrap()
            else {
                panic!("missing explicit class")
            };
            assert_eq!(explicit.outcome().unwrap(), expected);
            let SafetySelection::Classes(ClassDiscovery::Attempt {
                check: selected, ..
            }) = study_safety_selection(&doc, "Run", "Safe", limit, SafetyGoal::Verdict).unwrap()
            else {
                panic!("lost useful owner symmetry at width {width}")
            };
            assert_eq!(selected.outcome().unwrap(), expected);
            assert_eq!(selected.projection.stats.work, limit);
        }
    }
}

// A field count can hide independent choices inside a collection.
// Keep the explicit route usable even where the heuristic misses a win.
#[test]
fn one_queue_can_still_benefit_from_explicit_discovery() {
    use model_workbench::{ClassDiscovery, study_discovered_classes};
    for (condition, cost, ordinary, outcome) in [
        ("queueHasRoom(owner)", 885, 1156, Outcome::Violation),
        (
            "queueHasRoom(owner) or owner != []",
            2135,
            7484,
            Outcome::Holds,
        ),
    ] {
        let doc = prepare(&format!(
            "model Assignment {{
            enum User {{ User0, User1, User2 }}
            var owner: Seq<User, 4>
            init {{ owner == [] }}
            action assign(u: User) when queueHasRoom(owner) {{ owner := append(owner, u) }}
            invariant Safe = {condition}
            scenario Run {{}}
            check Safe in Run
        }}"
        ))
        .unwrap();
        let labeled = check(&doc, "Run", "Safe", Some(ordinary)).unwrap();
        assert_eq!(labeled.stats.work, ordinary);
        assert_eq!(labeled.outcome, outcome);
        for limit in [cost - 1, cost] {
            let ClassDiscovery::Attempt {
                check: explicit, ..
            } = study_discovered_classes(&doc, "Run", "Safe", limit).unwrap()
            else {
                panic!("missing queue symmetry")
            };
            assert_eq!(
                explicit.outcome().unwrap(),
                if limit == cost {
                    outcome
                } else {
                    Outcome::Cutoff
                }
            );
            if limit == cost && outcome == Outcome::Violation {
                replay(&doc, &explicit.trace.unwrap().unwrap(), Some(100_000)).unwrap();
            }
        }
        // Either route is acceptable if the selector improves.
        for limit in [cost, ordinary] {
            let result =
                match study_safety_selection(&doc, "Run", "Safe", limit, SafetyGoal::Verdict)
                    .unwrap()
                {
                    SafetySelection::Ordinary { report, .. } => report.outcome,
                    SafetySelection::Classes(ClassDiscovery::Attempt { check, .. }) => {
                        check.outcome().unwrap()
                    }
                    _ => panic!("unexpected queue route"),
                };
            assert!(result == outcome || (limit < ordinary && result == Outcome::Cutoff));
        }
    }
}
