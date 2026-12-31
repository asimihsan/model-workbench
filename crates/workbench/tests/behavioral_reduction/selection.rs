// SPDX-License-Identifier: MPL-2.0
use model_workbench::{
    ClassDiscovery, OrdinaryReason, Outcome, SafetyGoal, SafetySelection, check, encode_trace,
    prepare, replay, study_safety_selection,
};
use std::fmt::Write;

const SOURCE: &str =
    include_str!("../../../../examples/transactional-outbox/inductive_outbox.model");

fn outbox(n: usize, active: bool) -> String {
    let (mut vars, mut init, mut actions) = (String::new(), String::new(), String::new());
    for i in 0..n {
        writeln!(vars, "var bit{i}: Bool").unwrap();
        write!(init, " and not bit{i}").unwrap();
        if active {
            writeln!(
                actions,
                "action set{i}() when not bit{i} {{ bit{i} := true }}"
            )
            .unwrap();
        }
    }
    SOURCE
        .replace("init {", &format!("{vars} init {{"))
        .replace("not sent }", &format!("not sent{init} }}"))
        .replace(
            "invariant DurablePublication",
            &format!("{actions} invariant DurablePublication"),
        )
}

#[test]
fn preserve_first_failure_at_the_original_limit() {
    let doc = prepare(SOURCE).unwrap();
    for limit in [0, 183, 184, 256, 257] {
        let SafetySelection::Ordinary {
            reason,
            discovery_work,
            report,
        } = study_safety_selection(
            &doc,
            "Speculative",
            "DurablePublication",
            limit,
            SafetyGoal::Verdict,
        )
        .unwrap()
        else {
            panic!("expected ordinary")
        };
        assert_eq!(reason, OrdinaryReason::SmallLayout);
        assert_eq!(discovery_work, 0);
        assert_eq!(report.stats.work, limit.min(184));
        if limit < 184 {
            assert_eq!(report.outcome, Outcome::Cutoff);
            assert!(report.witness.is_none());
        } else {
            assert_eq!(report.outcome, Outcome::Violation);
            let verified = replay(&doc, &encode_trace(&report).unwrap(), Some(184)).unwrap();
            assert_eq!(
                verified
                    .witness
                    .steps
                    .iter()
                    .map(|s| s.action.as_str())
                    .collect::<Vec<_>>(),
                ["stage", "relay"]
            );
        }
    }
}

#[test]
fn wide_outbox_uses_projection_only_for_a_verdict() {
    let doc = prepare(&outbox(16, true)).unwrap();
    let run =
        |limit, goal| study_safety_selection(&doc, "Atomic", "DurableQueue", limit, goal).unwrap();
    let SafetySelection::Projection {
        check: result,
        discovery_work: 0,
    } = run(1_000_000, SafetyGoal::Verdict)
    else {
        panic!("expected projection")
    };
    assert_eq!(result.outcome().unwrap(), Outcome::Holds);
    let stats = &result.projection.stats;
    assert_eq!((stats.states, stats.named_edges), (3, 3 * 16 + 2));
    for limit in [stats.work - 1, stats.work] {
        let SafetySelection::Projection {
            check: boundary, ..
        } = run(limit, SafetyGoal::Verdict)
        else {
            panic!("expected projection")
        };
        assert_eq!(
            boundary.outcome().unwrap(),
            if limit == stats.work {
                Outcome::Holds
            } else {
                Outcome::Cutoff
            }
        );
        assert_eq!(boundary.projection.stats.work, limit);
    }
    let SafetySelection::Ordinary { reason, report, .. } = run(1_000_000, SafetyGoal::Labeled)
    else {
        panic!("lost labeled request")
    };
    assert_eq!(reason, OrdinaryReason::Labeled);
    assert_eq!(report.outcome, Outcome::Cutoff);
    assert_eq!(report.stats.work, 1_000_000);
}

#[test]
fn do_not_restart_after_discovery_or_replay_cutoff() {
    let doc = prepare(&super::authorization(true)).unwrap();
    let run = |limit| {
        study_safety_selection(
            &doc,
            "JointPromotion",
            "NoUnexpectedAdmin",
            limit,
            SafetyGoal::Verdict,
        )
        .unwrap()
    };
    let SafetySelection::Classes(ClassDiscovery::Attempt {
        check,
        discovery_work,
        ..
    }) = run(50_000_000)
    else {
        panic!("expected certified search")
    };
    assert!(discovery_work > 257);
    assert!(
        matches!(run(discovery_work-1),SafetySelection::Classes(ClassDiscovery::DiscoveryCutoff{work}) if work==discovery_work-1)
    );
    let SafetySelection::Classes(ClassDiscovery::Attempt { check: short, .. }) =
        run(check.projection.stats.work - 1)
    else {
        panic!("missing cutoff")
    };
    assert_eq!(short.outcome().unwrap(), Outcome::Cutoff);
    assert!(short.trace.is_none());
    let trace = check.trace.unwrap().unwrap();
    let verified = replay(&doc, &trace, Some(1_000_000)).unwrap();
    assert_eq!(
        verified
            .witness
            .steps
            .iter()
            .map(|s| s.action.as_str())
            .collect::<Vec<_>>(),
        ["issue", "accept", "delegate", "review", "promote"]
    );
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]
    #[test]
    fn selected_results_agree_with_independent_outbox_histories(
        width in 0usize..=5, active in proptest::bool::ANY, early in proptest::bool::ANY,
        labeled in proptest::bool::ANY
    ) {
        let doc=prepare(&outbox(width,active)).unwrap();
        let scenario=if early {"Speculative"}else{"Atomic"};
        let expected=if early {Outcome::Violation}else{Outcome::Holds};
        let ordinary=check(&doc,scenario,"DurablePublication",Some(1_000_000)).unwrap();
        assert_eq!(ordinary.outcome,expected);
        let goal=if labeled {SafetyGoal::Labeled}else{SafetyGoal::Verdict};
        let trace=match study_safety_selection(&doc,scenario,"DurablePublication",1_000_000,goal).unwrap(){
            SafetySelection::Ordinary{report,..}=>{
                assert!(labeled||!active||width<=1);
                assert_eq!(report.stats,ordinary.stats);
                assert_eq!(report.outcome,expected);
                early.then(||encode_trace(&report).unwrap())
            }
            SafetySelection::Projection{check: result,discovery_work:0}=>{
                assert!(!labeled&&active&&width>=2);
                assert_eq!(result.outcome().unwrap(),expected);
                result.trace.transpose().unwrap()
            }
            SafetySelection::Projection{..}|SafetySelection::Classes(_)=>panic!("no classes"),
        };
        assert_eq!(trace.is_some(),early);
        if let Some(bytes)=trace {
            let verified=replay(&doc,&bytes,Some(1_000_000)).unwrap();
            assert_eq!(verified.witness.steps.iter().map(|s|s.action.as_str()).collect::<Vec<_>>(),["stage","relay"]);
        }
    }
}

#[test]
fn a_nonexchangeable_enum_does_not_send_a_wide_layout_back_to_labeled_search() {
    let source = outbox(16, true).replace(
        "const earlyEnqueue",
        "enum Spare { A, B } var marker: Spare const earlyEnqueue",
    );
    let doc = prepare(&source.replace("init {", "init { marker == A and ")).unwrap();
    let run = |limit| {
        study_safety_selection(&doc, "Atomic", "DurableQueue", limit, SafetyGoal::Verdict).unwrap()
    };
    let SafetySelection::Projection {
        check,
        discovery_work,
    } = run(1_000_000)
    else {
        panic!("nonexchangeable enum displaced projection")
    };
    assert_eq!(check.outcome().unwrap(), Outcome::Holds);

    let ClassDiscovery::NoCandidates { work } =
        model_workbench::study_discovered_classes(&doc, "Atomic", "DurableQueue", 1_000_000)
            .unwrap()
    else {
        panic!()
    };
    assert_eq!(discovery_work, work);
    assert!(work > 257);
    let original =
        model_workbench::check_reduced_safety(&doc, "Atomic", "DurableQueue", &[], 1_000_000, true)
            .unwrap();
    assert_eq!(
        check.projection.stats.work,
        original.projection.stats.work + work
    );
    assert_eq!(
        check.projection.analysis_work,
        original.projection.analysis_work + work
    );
    for limit in [
        work,
        work + 1,
        check.projection.stats.work - 1,
        check.projection.stats.work,
    ] {
        let SafetySelection::Projection {
            check: actual,
            discovery_work,
        } = run(limit)
        else {
            panic!("wrong route")
        };
        let expected = model_workbench::check_reduced_safety(
            &doc,
            "Atomic",
            "DurableQueue",
            &[],
            limit - work,
            true,
        )
        .unwrap();
        assert_eq!(discovery_work, work);
        assert_eq!(
            actual.projection.stats.work,
            expected.projection.stats.work + work
        );
        assert_eq!(
            actual.projection.analysis_work,
            expected.projection.analysis_work + work
        );
        assert_eq!(actual.projection.cutoff, expected.projection.cutoff);
        assert_eq!(actual.outcome().unwrap(), expected.outcome().unwrap());
    }
}

#[test]
fn unsuccessful_scan_preserves_ordinary_work_and_trace_on_the_remaining_allowance() {
    // 31 possible sequences times eight Boolean combinations. This keeps
    // the unsuccessful discovery path between the two layout thresholds.
    let source = SOURCE
        .replace(
            "const earlyEnqueue",
            "enum Spare { A, B } var marker: Seq<Spare, 4> const earlyEnqueue",
        )
        .replace("init {", "init { marker == [A] and ")
        .replace("committed := true", "marker := marker committed := true");
    let doc = prepare(&source).unwrap();
    let scenario = "Speculative";
    let property = "DurablePublication";
    let ClassDiscovery::NoCandidates { work } =
        model_workbench::study_discovered_classes(&doc, scenario, property, 10000).unwrap()
    else {
        panic!()
    };
    assert!(work > 0);
    let cost = check(&doc, scenario, property, Some(10000))
        .unwrap()
        .stats
        .work;
    for limit in [work, work + 1, work + cost - 1, work + cost, 10000] {
        let SafetySelection::Ordinary {
            report,
            reason,
            discovery_work,
        } = study_safety_selection(&doc, scenario, property, limit, SafetyGoal::Verdict).unwrap()
        else {
            panic!("expected ordinary")
        };
        assert_eq!(reason, OrdinaryReason::NoClass);
        assert_eq!(discovery_work, work);
        let expected = check(&doc, scenario, property, Some(limit - work)).unwrap();
        assert_eq!(report.stats.work, expected.stats.work + work);
        assert_eq!(report.outcome, expected.outcome);
        assert_eq!(report.stats.states, expected.stats.states);
        assert_eq!(report.stats.named_edges, expected.stats.named_edges);
        assert_eq!(
            report.stats.structural_work + report.stats.transition_work,
            report.stats.work
        );
        if report.outcome == Outcome::Violation {
            assert_eq!(
                encode_trace(&report).unwrap(),
                encode_trace(&expected).unwrap()
            );
        }
    }
}

#[test]
fn class_refusal_never_changes_to_an_ordinary_verdict() {
    let doc = prepare(
        "model Peers {
        enum Peer { First, Second }
        var owner: Peer
        init { true }
        action assign(p: Peer) where { owner' == p }
        invariant Safe = owner == owner
        scenario S {}
        check Safe in S
    }",
    )
    .unwrap();
    let run = |goal| study_safety_selection(&doc, "S", "Safe", 100_000, goal).unwrap();
    let SafetySelection::Classes(ClassDiscovery::Attempt { check: attempt, .. }) =
        run(SafetyGoal::Verdict)
    else {
        panic!("lost refusal")
    };
    assert_eq!(
        attempt.projection.outcome,
        model_workbench::ProjectionOutcome::Unsupported
    );
    assert_eq!(attempt.projection.stats.states, 0);
    assert!(attempt.trace.is_none());
    let expected = check(&doc, "S", "Safe", Some(100_000)).unwrap();
    let SafetySelection::Ordinary {
        report,
        discovery_work: 0,
        reason: OrdinaryReason::Labeled,
    } = run(SafetyGoal::Labeled)
    else {
        panic!("lost labeled request")
    };
    assert_eq!(report.outcome, Outcome::Holds);
    assert_eq!(report.coverage, expected.coverage);
    assert_eq!(report.stats, expected.stats);
    assert_eq!(report.stats.states, 2);
}

#[test]
fn neither_branch_accepts_an_unbound_query() {
    let doc = prepare(&SOURCE.replace("bind earlyEnqueue = true", "")).unwrap();
    for goal in [SafetyGoal::Labeled, SafetyGoal::Verdict] {
        for limit in [256, 257] {
            let error =
                study_safety_selection(&doc, "Speculative", "DurablePublication", limit, goal)
                    .unwrap_err();
            assert_eq!(error.kind, model_workbench::DiagnosticKind::Unsupported);
        }
    }
}

#[test]
fn increasing_the_allowance_cannot_displace_the_outbox_failure_with_unused_sorts() {
    let spare = (0..258)
        .map(|i| format!("enum Extra{i} {{ Left{i}, Right{i} }}\n"))
        .collect::<String>();
    let source = SOURCE.replace("const earlyEnqueue", &format!("{spare}const earlyEnqueue"));
    let doc = prepare(&source).unwrap();
    for limit in [256, 257] {
        let observed = study_safety_selection(
            &doc,
            "Speculative",
            "DurablePublication",
            limit,
            SafetyGoal::Verdict,
        )
        .unwrap();
        let SafetySelection::Ordinary {
            report,
            discovery_work: 0,
            ..
        } = observed
        else {
            panic!("unused sorts displaced the early violation at {limit}: {observed:?}")
        };
        assert_eq!(report.outcome, Outcome::Violation);
        assert_eq!(report.stats.work, 184);
    }
}

#[test]
fn writable_collections_can_make_a_small_layout_worth_projecting() {
    let tiny = super::authorization(false);
    let lease = include_str!("../../../../examples/lease-cancellation/lease_cancellation.model");
    for (source, scenario, property, limit, outcome) in [
        (
            tiny.as_str(),
            "Repaired",
            "AuthorizationSafe",
            40_000,
            Outcome::Holds,
        ),
        (lease, "Safe", "Exclusive", 15_000, Outcome::Holds),
        (lease, "Broken", "Exclusive", 20_000, Outcome::Violation),
    ] {
        let doc = prepare(source).unwrap();
        assert_eq!(
            check(&doc, scenario, property, Some(limit))
                .unwrap()
                .outcome,
            Outcome::Cutoff
        );
        let run = |limit| {
            study_safety_selection(&doc, scenario, property, limit, SafetyGoal::Verdict).unwrap()
        };
        let SafetySelection::Projection {
            check: result,
            discovery_work,
        } = run(limit)
        else {
            panic!("missed projection on {scenario}")
        };
        assert_eq!(result.outcome().unwrap(), outcome);
        let cost = result.projection.stats.work;
        assert!(cost <= limit);
        for allowance in [cost - 1, cost] {
            let SafetySelection::Projection {
                check: actual,
                discovery_work: prefix,
            } = run(allowance)
            else {
                panic!("route changed")
            };
            let expected = model_workbench::check_reduced_safety(
                &doc,
                scenario,
                property,
                &[],
                allowance - prefix,
                true,
            )
            .unwrap();
            assert_eq!(prefix, discovery_work);
            assert_eq!(
                actual.projection.stats.work,
                expected.projection.stats.work + prefix
            );
            assert_eq!(
                actual.outcome().unwrap(),
                if allowance == cost {
                    outcome
                } else {
                    Outcome::Cutoff
                }
            );
            assert_eq!(actual.trace, expected.trace);
            if let Some(trace) = actual.trace {
                replay(&doc, &trace.unwrap(), Some(100_000)).unwrap();
            }
        }
    }
}

#[test]
fn unwritten_flags_preserve_the_ordinary_early_failure_budget() {
    let doc = prepare(&outbox(3, false)).unwrap();
    let expected = check(&doc, "Speculative", "DurablePublication", Some(100_000)).unwrap();
    assert_eq!(expected.outcome, Outcome::Violation);
    let SafetySelection::Ordinary { report, .. } = study_safety_selection(
        &doc,
        "Speculative",
        "DurablePublication",
        expected.stats.work,
        SafetyGoal::Verdict,
    )
    .unwrap() else {
        panic!("inactive flags displaced the early failure")
    };
    assert_eq!(report.stats, expected.stats);
    assert_eq!(
        encode_trace(&report).unwrap(),
        encode_trace(&expected).unwrap()
    );
}
