// SPDX-License-Identifier: MPL-2.0

use model_workbench::{ClassDiscovery, Outcome, prepare, replay, study_discovered_classes};

#[test]
fn fixed_authorization_proposes_only_the_unnamed_roles_and_replays_joint_promotion() {
    let source = super::authorization(true);
    let doc = prepare(&source).unwrap();
    for (scenario, property, expected) in [
        ("Repaired", "AuthorizationSafe", Outcome::Holds),
        ("JointPromotion", "NoUnexpectedAdmin", Outcome::Violation),
    ] {
        let ClassDiscovery::Attempt {
            proposed,
            discovery_work,
            check,
        } = study_discovered_classes(&doc, scenario, property, 50_000_000).unwrap()
        else {
            panic!("expected class search");
        };
        assert_eq!(proposed, [("Role", vec!["Viewer", "Role2"])]);
        assert!(discovery_work > 0 && discovery_work < check.projection.stats.work);
        assert_eq!(check.outcome().unwrap(), expected);
        if scenario == "Repaired" {
            assert_eq!(
                (
                    check.projection.stats.states,
                    check.projection.stats.named_edges
                ),
                (1573, 6862)
            );
            assert!(check.trace.is_none());
        } else {
            let trace = check.trace.unwrap().unwrap();
            let verified = replay(&doc, &trace, Some(1_000_000)).unwrap();
            let actions = verified
                .witness
                .steps
                .iter()
                .map(|step| step.action.as_str())
                .collect::<Vec<_>>();
            assert_eq!(
                actions,
                ["issue", "accept", "delegate", "review", "promote"]
            );
        }
    }
}

#[test]
#[ignore = "release-mode Medium authorization qualification"]
fn medium_without_supplied_classes() {
    let source = super::authorization(true)
        .replace("U0, U1, U2 }", "U0, U1, U2, U3 }")
        .replace("space0, space1 }", "space0, space1, space2 }")
        .replace(
            "channel0, channel1, channel2 }",
            "channel0, channel1, channel2, channel3 }",
        )
        .replace("Administrator, Role2 }", "Administrator, Role2, Role3 }")
        .replace("channel2: space0", "channel2: space2, channel3: space0");
    let doc = prepare(&source).unwrap();
    let started = std::time::Instant::now();
    let ClassDiscovery::Attempt {
        proposed,
        discovery_work,
        check,
    } = study_discovered_classes(&doc, "Repaired", "AuthorizationSafe", 500_000_000).unwrap()
    else {
        panic!("expected class search");
    };
    assert_eq!(
        proposed,
        [
            ("Role", vec!["Viewer", "Role2", "Role3"]),
            ("User", vec!["U2", "U3"])
        ]
    );
    assert_eq!(check.outcome().unwrap(), Outcome::Holds);
    assert_eq!(
        (
            check.projection.stats.states,
            check.projection.stats.named_edges
        ),
        (4145, 18695)
    );
    eprintln!(
        "elapsed {:?} discovery {} total {}",
        started.elapsed(),
        discovery_work,
        check.projection.stats.work
    );
}

#[test]
fn an_unused_enum_cannot_turn_an_empty_proposal_into_a_failed_lift() {
    let doc = prepare("model Unused { enum Spare { A, B } var bit: Bool init { not bit } invariant Good = not bit scenario S {} check Good in S }").unwrap();
    assert!(matches!(
        study_discovered_classes(&doc, "S", "Good", 1000).unwrap(),
        ClassDiscovery::NoCandidates { .. }
    ));
    assert!(study_discovered_classes(&doc, "S", "Missing", 0).is_err());
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]
    #[test]
    fn discovery_cost_is_an_exact_prefix_of_explicit_class_execution(
        width in 4usize..=7, offset in 0usize..7, helper in proptest::bool::ANY,
        violation in proptest::bool::ANY, fraction in 0u64..=100
    ) {
        use model_workbench::{ReducedCheckOptions, check_reduced_safety_with_options};
        use model_workbench_core::BindingStrategy;
        let names=(0..width).map(|i|format!("R{i}")).collect::<Vec<_>>();
        let fixed=&names[offset%width];
        let other=&names[(offset+1)%width];
        let members=names.iter().filter(|name| *name!=fixed && (!helper || *name!=other)).map(String::as_str).collect::<Vec<_>>();
        let guard=if helper {"permitted(r)"} else {"true"};
        let property=if violation {"owner == original"} else {"owner == owner"};
        let source=format!("model Assign {{
            enum Spare {{ X, Y }}
            enum Role {{ {} }}
            const original: Role
            var owner: Role
            init {{ owner == original }}
            fn permitted(r: Role): Bool = r != {other}
            action assign(r: Role) when {guard} {{ owner := r }}
            invariant Safe = {property}
            scenario Parent {{ bind original = {fixed} }}
            scenario Child extends Parent {{}}
            check Safe in Child
        }}",names.join(", "));
        let doc=prepare(&source).unwrap();
        let discover = |limit|study_discovered_classes(&doc,"Child","Safe",limit).unwrap();
        let ClassDiscovery::Attempt { proposed, discovery_work:d, check }=discover(1_000_000) else {panic!("missing proposal")};
        assert_eq!(proposed,[("Role",members.clone())]);
        assert_eq!(check.outcome().unwrap(),if violation {Outcome::Violation} else {Outcome::Holds});
        if violation {
            let verified=replay(&doc,check.trace.as_ref().unwrap().as_ref().unwrap(),Some(100_000)).unwrap();
            assert_eq!(verified.witness.steps.len(),1);
        }
        assert!(matches!(discover(d-1),ClassDiscovery::DiscoveryCutoff{work} if work==d-1));
        let cost=check.projection.stats.work-d;
        for limit in [0,cost*fraction/100,cost-1,cost] {
            let explicit=check_reduced_safety_with_options(&doc,"Child","Safe",&[("Role",&members)],
                ReducedCheckOptions {work_limit:limit,include_trace:true,analysis_work_limit:None,
                    bindings:BindingStrategy::Membership,empty_cache:None}).unwrap();
            let ClassDiscovery::Attempt { discovery_work,check:actual,.. }=discover(limit+d) else {panic!("lost class")};
            assert_eq!(discovery_work,d);
            let a=&actual.projection;
            let e=&explicit.projection;
            assert_eq!(a.stats.work,e.stats.work+d);
            assert_eq!(a.analysis_work,e.analysis_work+d);
            assert_eq!(a.replay_work,e.replay_work);
            assert_eq!(a.cutoff,e.cutoff);
            assert_eq!(a.stats.states,e.stats.states);
            assert_eq!(a.stats.named_edges,e.stats.named_edges);
            assert_eq!(a.outcome,e.outcome);
            assert_eq!(actual.trace,explicit.trace);
        }
    }
}

#[test]
fn discovery_skips_the_enum_free_outbox_without_consuming_its_early_failure_budget() {
    let doc = prepare(include_str!(
        "../../../../examples/transactional-outbox/inductive_outbox.model"
    ))
    .unwrap();
    assert!(matches!(
        study_discovered_classes(&doc, "Speculative", "DurablePublication", 184).unwrap(),
        ClassDiscovery::NoCandidates { work: 0 }
    ));
}

#[test]
fn only_sixteen_generators_can_be_proposed_even_with_two_wide_sorts() {
    let names = (0..20).map(|i| format!("R{i}")).collect::<Vec<_>>();
    let source = format!(
        "model Wide {{
        enum Role {{ {} }}
        enum Zone {{ Left, Right }}
        var owner: Role
        var area: Zone
        init {{ true }}
        invariant Safe = owner == owner and area == area
        scenario S {{}}
        check Safe in S
    }}",
        names.join(", ")
    );
    let doc = prepare(&source).unwrap();
    let ClassDiscovery::Attempt { proposed, .. } =
        study_discovered_classes(&doc, "S", "Safe", 100_000).unwrap()
    else {
        panic!("expected capped class")
    };
    assert_eq!(proposed.len(), 1);
    assert_eq!(proposed[0].0, "Role");
    assert_eq!(proposed[0].1, names[..17]);
}

#[test]
fn a_proposal_does_not_authorize_a_relational_action() {
    let doc = prepare(
        "model Unsupported {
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
    let ClassDiscovery::Attempt {
        proposed,
        discovery_work,
        check,
    } = study_discovered_classes(&doc, "S", "Safe", 100_000).unwrap()
    else {
        panic!("expected class proposal")
    };
    assert_eq!(proposed, [("Peer", vec!["First", "Second"])]);
    assert_eq!(
        check.projection.outcome,
        model_workbench::ProjectionOutcome::Unsupported
    );
    assert!(check.projection.stats.work > discovery_work);
    assert_eq!(check.projection.stats.states, 0);
    assert!(check.trace.is_none());
}

fn check_axis_boundary(width: usize) {
    // Every pair is initial. Only one axis fits the 16-exchange allowance.
    // Above 32, the first sort cannot be an ordered axis at all.
    let names = (0..width).map(|i| format!("R{i}")).collect::<Vec<_>>();
    let source = format!(
        "model Assignment {{
            enum Role {{ {} }}
            enum Zone {{ East, West }}
            var role: Role
            var zone: Zone
            init {{ true }}
            invariant Defined = role == role and zone == zone
            scenario S {{}}
            check Defined in S
        }}",
        names.join(", ")
    );
    let doc = prepare(&source).unwrap();
    let ClassDiscovery::Attempt {
        proposed, check, ..
    } = study_discovered_classes(&doc, "S", "Defined", 5_000_000).unwrap()
    else {
        panic!("expected a usable class at width {width}");
    };
    let representatives = if width <= 32 {
        assert_eq!(proposed[0].0, "Role");
        assert_eq!(proposed[0].1, names[..17]);
        (width - 16) * 2
    } else {
        assert_eq!(proposed, [("Zone", vec!["East", "West"])]);
        width
    };
    assert_eq!(check.outcome().unwrap(), Outcome::Holds);
    assert_eq!(check.projection.stats.states, representatives);
}

#[test]
fn oversized_sort_cannot_displace_a_usable_class() {
    for width in 17..=40 {
        check_axis_boundary(width);
    }
}

#[test]
fn width_counts_payload_values_even_when_only_two_variants_can_be_swapped() {
    let doc = prepare(
        "model Payload {
        enum Role { Guest, Member, Custom(Bool, Bool, Bool, Bool, Bool) }
        var role: Role
        init { true }
        invariant Defined = role == role
        scenario S {}
        check Defined in S
    }",
    )
    .unwrap();
    // Three constructors, but 2 + 2^5 distinct atoms.
    assert!(matches!(
        study_discovered_classes(&doc, "S", "Defined", 5_000_000).unwrap(),
        ClassDiscovery::NoCandidates { .. }
    ));
}

#[test]
fn receipt_discovery_preserves_a_wrong_channel_failure_and_exact_cutoffs() {
    let original =
        include_str!("../../../../examples/authorization-scale/approval_membership_control.model");
    let broken = original.replace("recordedChannel := channel", "recordedChannel := Overview");
    for (source, expected) in [
        (original, Outcome::Holds),
        (broken.as_str(), Outcome::Violation),
    ] {
        let doc = prepare(source).unwrap();
        let property = "RecordedMatchesEndorsement";
        let ordinary = model_workbench::check(&doc, "Review", property, Some(5_000_000)).unwrap();
        assert_eq!(ordinary.outcome, expected);
        let discover = |limit| {
            let ClassDiscovery::Attempt {
                proposed, check, ..
            } = study_discovered_classes(&doc, "Review", property, limit).unwrap()
            else {
                panic!("expected reviewers")
            };
            assert_eq!(
                proposed,
                [("Reviewer", vec!["FirstReviewer", "SecondReviewer"])]
            );
            check
        };
        let result = discover(5_000_000);
        assert_eq!(result.outcome().unwrap(), expected);
        let cost = result.projection.stats.work;
        let exact = discover(cost);
        assert_eq!(exact.outcome().unwrap(), expected);
        assert_eq!(exact.trace, result.trace);
        let short = discover(cost - 1);
        assert_eq!(short.outcome().unwrap(), Outcome::Cutoff);
        assert!(short.trace.is_none());
        if expected == Outcome::Holds {
            assert_eq!(
                (ordinary.stats.states, result.projection.stats.states),
                (9, 5)
            );
        } else {
            let replayed = replay(&doc, &result.trace.unwrap().unwrap(), Some(5_000_000)).unwrap();
            let actions = replayed
                .witness
                .steps
                .iter()
                .map(|step| step.action.as_str())
                .collect::<Vec<_>>();
            assert_eq!(actions, ["endorse", "saveReceipt"]);
        }
    }
}

#[test]
fn a_retained_payload_does_not_displace_an_independent_class() {
    use model_workbench::{
        ReducedCheckOptions, ReductionDecision, ReductionDecline,
        check_reduced_safety_with_options, inspect_reduced_safety,
    };
    use model_workbench_core::BindingStrategy;
    let source = super::authorization(true).replace("U0, U1, U2 }", "U0, U1, U2, U3 }");
    let doc = prepare(&source).unwrap();
    let (scenario, property) = ("JointPromotion", "NoUnexpectedAdmin");
    let roles = ("Role", &["Viewer", "Role2"][..]);
    let users = ("User", &["U2", "U3"][..]);
    let limit = 50_000_000;
    let full = inspect_reduced_safety(&doc, scenario, property, &[roles, users], limit).unwrap();
    assert!(matches!(
        full.decision,
        ReductionDecision::Declined {
            reason: ReductionDecline::SymmetryLift,
            ..
        }
    ));
    let discover = |limit| study_discovered_classes(&doc, scenario, property, limit).unwrap();
    let ClassDiscovery::Attempt {
        proposed,
        discovery_work,
        check,
    } = discover(limit)
    else {
        panic!("no search")
    };
    assert_eq!(proposed, [("Role", vec!["Viewer", "Role2"])]);
    assert_eq!(check.outcome().unwrap(), Outcome::Violation);
    let verified = replay(
        &doc,
        check.trace.as_ref().unwrap().as_ref().unwrap(),
        Some(1_000_000),
    )
    .unwrap();
    assert_eq!(
        verified
            .witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["issue", "accept", "delegate", "review", "promote"]
    );
    let explicit = check_reduced_safety_with_options(
        &doc,
        scenario,
        property,
        &[roles],
        ReducedCheckOptions {
            work_limit: limit,
            include_trace: true,
            analysis_work_limit: None,
            bindings: BindingStrategy::Membership,
            empty_cache: None,
        },
    )
    .unwrap();
    assert_eq!(check.trace, explicit.trace);
    let total = check.projection.stats.work;
    assert_eq!(total, explicit.projection.stats.work + discovery_work);
    assert!(matches!(
        discover(discovery_work - 1),
        ClassDiscovery::ScreeningCutoff {
            phase: model_workbench::ProjectionCutoff::Planning,
            ..
        }
    ));
    let ClassDiscovery::Attempt { check: short, .. } = discover(total - 1) else {
        panic!("lost search")
    };
    assert_eq!(short.outcome().unwrap(), Outcome::Cutoff);
    assert!(short.trace.is_none());
}

#[test]
fn screening_drops_the_first_unusable_group_and_never_searches_an_empty_list() {
    for keep_second in [true, false] {
        let source = format!(
            "model Tags {{
            enum Actor {{ Alice, Bob }}
            enum Zone {{ East, West }}
            enum Tag {{ Missing, Present(Actor{}) }}
            var actor: Actor
            var zone: Zone
            var tag: Tag
            init {{ true }}
            invariant Defined = actor == actor and zone == zone and tag == tag
            scenario S {{}}
            check Defined in S
        }}",
            if keep_second { "" } else { ", Zone" }
        );
        let doc = prepare(&source).unwrap();
        let result = study_discovered_classes(&doc, "S", "Defined", 5_000_000).unwrap();
        if keep_second {
            let ClassDiscovery::Attempt {
                proposed, check, ..
            } = result
            else {
                panic!("expected zone")
            };
            assert_eq!(proposed, [("Zone", vec!["East", "West"])]);
            assert_eq!(check.outcome().unwrap(), Outcome::Holds);
            assert_eq!(check.projection.stats.states, 6);
        } else {
            assert!(matches!(result,ClassDiscovery::NoCandidates{work} if work>0));
        }
    }
}
