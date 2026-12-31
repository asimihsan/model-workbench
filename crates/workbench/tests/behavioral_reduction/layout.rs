// SPDX-License-Identifier: MPL-2.0
use model_workbench::{
    ClassDiscovery, Outcome, SafetyGoal, SafetySelection, check, prepare, replay,
    study_safety_selection,
};

#[test]
fn unordered_inbox_state_excludes_only_the_ordered_key_before_traversal() {
    let doc = prepare(include_str!(
        "../../../../examples/durable-inbox/durable_inbox.model"
    ))
    .unwrap();
    for (scenario, property, outcome) in [
        ("Safe", "AtMostOnce", Outcome::Holds),
        ("Split", "AtMostOnce", Outcome::Violation),
        ("Forgotten", "AtMostOnce", Outcome::Violation),
        ("Safe", "AckedEffect", Outcome::Holds),
        ("LostEffect", "AckedEffect", Outcome::Violation),
        ("Safe", "Defined", Outcome::Holds),
        ("Split", "Defined", Outcome::Holds),
        ("Forgotten", "Defined", Outcome::Holds),
        ("LostEffect", "Defined", Outcome::Holds),
    ] {
        let run = |limit| {
            study_safety_selection(&doc, scenario, property, limit, SafetyGoal::Verdict).unwrap()
        };
        let SafetySelection::Projection {
            check: result,
            discovery_work: scan,
        } = run(100_000)
        else {
            panic!("ordered symmetry displaced plain projection for {property} in {scenario}");
        };
        assert_eq!(result.outcome().unwrap(), outcome);
        assert_eq!(
            check(&doc, scenario, property, Some(100_000))
                .unwrap()
                .outcome,
            outcome
        );
        assert!(scan > 0);
        assert!(
            matches!(run(scan-1), SafetySelection::Classes(ClassDiscovery::DiscoveryCutoff{work}) if work==scan-1)
        );
        let complete = result.projection.stats.work;
        for limit in [scan, scan + 1, complete - 1, complete] {
            let SafetySelection::Projection {
                check: actual,
                discovery_work,
            } = run(limit)
            else {
                panic!("route changed")
            };
            let expected = model_workbench::check_reduced_safety(
                &doc,
                scenario,
                property,
                &[],
                limit - scan,
                true,
            )
            .unwrap();
            assert_eq!(discovery_work, scan);
            assert_eq!(
                actual.projection.stats.work,
                expected.projection.stats.work + scan
            );
            assert_eq!(
                actual.projection.analysis_work,
                expected.projection.analysis_work + scan
            );
            assert_eq!(actual.projection.cutoff, expected.projection.cutoff);
            assert_eq!(
                actual.outcome().unwrap(),
                if limit == complete {
                    outcome
                } else {
                    Outcome::Cutoff
                }
            );
            let trace = actual.trace.transpose().unwrap();
            assert_eq!(trace, expected.trace.transpose().unwrap());
            assert_eq!(
                trace.is_some(),
                limit == complete && outcome == Outcome::Violation
            );
            if let Some(bytes) = trace {
                replay(&doc, &bytes, Some(100_000)).unwrap();
            }
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]
    #[test]
    fn nested_unordered_fields_cannot_displace_a_one_step_violation(
        depth in 1..=3usize, map in proptest::bool::ANY, flags in 0..=5usize,
        width in 2..=5usize,
    ) {
        let names=(0..width).map(|i|format!("User{i}")).collect::<Vec<_>>().join(", ");
        let mut sort=if map {"TotalMap<User, Bool>"} else {"Set<User>"}.to_owned();
        for _ in 0..depth {sort=format!("Seq<{sort}, 1>");}
        let fields=(0..flags).map(|i|format!("var flag{i}: Bool ")).collect::<String>();
        let init=(0..flags).map(|i|format!(" and not flag{i}")).collect::<String>();
        let actions=(0..flags).map(|i|format!("action mark{i}() when not flag{i} {{ flag{i} := true }} ")).collect::<String>();
        let source=format!("model Pending {{
            enum User {{ {names} }}
            var pending: {sort}
            var sent: Bool
            {fields}
            init {{ pending == [] and not sent {init} }}
            action send(u: User) when not sent {{ sent := true }}
            {actions}
            invariant Safe = not sent
            scenario S {{}}
            check Safe in S
        }}");
        let doc=prepare(&source).unwrap();
        let (trace,scan)=match study_safety_selection(&doc,"S","Safe",100_000,SafetyGoal::Verdict).unwrap(){
            SafetySelection::Projection{check,discovery_work}=>{
                assert!(flags>3);
                (check.trace.unwrap().unwrap(),discovery_work)
            }
            SafetySelection::Ordinary{report,discovery_work,..}=>{
                assert!(flags<=3);
                (model_workbench::encode_trace(&report).unwrap(),discovery_work)
            }
            _=> panic!("unexpected symmetry attempt"),
        };
        // Discovery scans the same expressions. Only the layout walk
        // sees the additional sequence layer around the empty collection.
        let deeper=source.replace(&format!("var pending: {sort}"),&format!("var pending: Seq<{sort}, 1>"));
        let deeper=prepare(&deeper).unwrap();
        let ClassDiscovery::NoCandidates{work}=model_workbench::study_discovered_classes(
            &deeper,"S","Safe",100_000
        ).unwrap() else {panic!("nested key accepted")};
        let ClassDiscovery::NoCandidates{work:explicit}=model_workbench::study_discovered_classes(
            &doc,"S","Safe",100_000
        ).unwrap() else {panic!("nested key accepted")};
        assert_eq!(work,explicit+1);
        assert_eq!(scan,if flags<=3 {0} else {explicit});
        let verified=replay(&doc,&trace,Some(100_000)).unwrap();
        assert_eq!(verified.witness.steps.len(),1);
        assert_eq!(verified.witness.steps[0].action,"send");
    }
}

#[test]
fn unwritten_initial_choices_still_expand_the_layout() {
    let source = "model Seeds {
        var a: Bool var b: Bool var c: Bool var d: Bool var e: Bool
        init { true }
        invariant Safe = true
        scenario S {}
        check Safe in S
    }";
    for (initial, states) in [
        ("true", 32),
        (
            "a in {true, false} and not b and not c and not d and not e",
            2,
        ),
    ] {
        let doc =
            prepare(&source.replace("init { true }", &format!("init {{ {initial} }}"))).unwrap();
        let ordinary = check(&doc, "S", "Safe", Some(100_000)).unwrap();
        assert_eq!(ordinary.stats.states, states);
        let SafetySelection::Projection { check, .. } =
            study_safety_selection(&doc, "S", "Safe", 100_000, SafetyGoal::Verdict).unwrap()
        else {
            panic!("lost the projection of distinct initial configurations");
        };
        assert_eq!(check.outcome().unwrap(), Outcome::Holds);
        assert_eq!(check.projection.stats.states, 1);
    }
}

#[test]
fn large_sequence_domain_cannot_authorize_projection_for_a_relation() {
    let doc = prepare(
        "model Queue {
        var data: Seq<Bool, 8>
        init { data == [] }
        action hold() where { data' == data }
        invariant Safe = true
        scenario S {}
        check Safe in S
    }",
    )
    .unwrap();
    let expected = check(&doc, "S", "Safe", Some(1_000_000)).unwrap();
    assert_eq!(expected.outcome, Outcome::Holds);
    assert_eq!(expected.stats.states, 1);
    let SafetySelection::Ordinary {
        report,
        reason: model_workbench::OrdinaryReason::RelationalAction,
        ..
    } = study_safety_selection(&doc, "S", "Safe", 1_000_000, SafetyGoal::Verdict).unwrap()
    else {
        panic!("relational action sent to unsupported projection");
    };
    assert_eq!(report.stats, expected.stats);
    assert_eq!(report.outcome, expected.outcome);
}

#[test]
fn projection_threshold_counts_possible_values_even_for_a_full_update() {
    // A Boolean sequence of length 0..7 has 255 values. Eight identities
    // have 256 subsets. The unchanged update still writes the only field.
    for (sort, empty, projects) in [("Seq<Bool, 7>", "[]", false), ("Set<User>", "{}", true)] {
        let source = format!(
            "model Choices {{
            sig User
            var data: {sort}
            init {{ data == {empty} }}
            action hold() when true {{ data := data }}
            invariant Safe = true
            scenario S {{ scope User = exactly 8 }}
            check Safe in S
        }}"
        );
        let doc = prepare(&source).unwrap();
        match study_safety_selection(&doc, "S", "Safe", 100_000, SafetyGoal::Verdict).unwrap() {
            SafetySelection::Projection { check, .. } => {
                assert!(projects);
                assert_eq!(check.outcome().unwrap(), Outcome::Holds);
            }
            SafetySelection::Ordinary { report, .. } => {
                assert!(!projects);
                assert_eq!(report.outcome, Outcome::Holds);
            }
            _ => panic!("unexpected class proposal"),
        }
    }
}

#[test]
fn a_full_dependency_closure_preserves_the_early_lease_failure() {
    let doc = prepare(include_str!(
        "../../../../examples/lease-cancellation/lease_cancellation.model"
    ))
    .unwrap();
    let run = |limit| {
        study_safety_selection(
            &doc,
            "Named",
            "LeadNeverCanceled",
            limit,
            SafetyGoal::Verdict,
        )
        .unwrap()
    };
    let SafetySelection::Ordinary {
        report,
        discovery_work,
        ..
    } = run(1397)
    else {
        panic!("projection dropped no fields")
    };
    assert_eq!(report.outcome, Outcome::Violation);
    let total = report.stats.work;
    assert_eq!(total, 803 + discovery_work);
    let bytes = model_workbench::encode_trace(&report).unwrap();
    let trace = replay(&doc, &bytes, Some(275)).unwrap();
    assert_eq!(
        trace
            .witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["request", "cancel"]
    );
    for limit in [discovery_work, total - 1, total, total + 1] {
        let SafetySelection::Ordinary {
            report: actual,
            discovery_work: prefix,
            ..
        } = run(limit)
        else {
            panic!("route changed")
        };
        assert_eq!(prefix, discovery_work);
        let expected = check(&doc, "Named", "LeadNeverCanceled", Some(limit - prefix)).unwrap();
        assert_eq!(actual.stats.work, expected.stats.work + prefix);
        assert_eq!(actual.outcome, expected.outcome);
        assert_eq!(
            actual.outcome,
            if limit < total {
                Outcome::Cutoff
            } else {
                Outcome::Violation
            }
        );
        if limit < total {
            assert!(actual.witness.is_none());
        } else {
            assert_eq!(model_workbench::encode_trace(&actual).unwrap(), bytes);
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]
    #[test]
    fn chained_guards_switch_routes_only_when_a_field_can_be_dropped(
        count in 5usize..=8, reverse in proptest::bool::ANY, blocked in proptest::bool::ANY,
    ) {
        let mut source = String::from("model Chain { ");
        for i in 0..count {source.push_str(&format!("var ready{i}: Bool "));}
        source.push_str("init { true");
        for i in 0..count {source.push_str(&format!(" and not ready{i}"));}
        source.push_str(" } ");
        for j in 0..count {
            let i=if reverse {count-1-j}else{j};
            let guard=if i==0 {(!blocked).to_string()}else{format!("ready{}",i-1)};
            source.push_str(&format!("action start{i}() when {guard} {{ ready{i} := true }} "));
        }
        for full in [false,true] {
            let last=if full {count-1}else{count-2};
            let doc=prepare(&format!("{source} invariant Safe = not ready{last} scenario S {{}} check Safe in S }}")).unwrap();
            let run=|limit| study_safety_selection(&doc,"S","Safe",limit,SafetyGoal::Verdict).unwrap();
            let (outcome,trace,cost)=match run(100_000){
                SafetySelection::Ordinary{reason,report,discovery_work}=>{
                    assert!(full);
                    assert_eq!(reason,model_workbench::OrdinaryReason::FullKey);
                    let expected=check(&doc,"S","Safe",Some(100_000)).unwrap();
                    assert_eq!(report.stats.work,expected.stats.work+discovery_work);
                    assert!(matches!(run(discovery_work-1),SafetySelection::Projection{check,..} if check.outcome().unwrap()==Outcome::Cutoff));
                    (report.outcome,report.witness.as_ref().map(|_|model_workbench::encode_trace(&report).unwrap()),report.stats.work)
                }
                SafetySelection::Projection{check,..}=>{
                    assert!(!full);
                    (check.outcome().unwrap(),check.trace.transpose().unwrap(),check.projection.stats.work)
                }
                _=>panic!("unexpected symmetry"),
            };
            // Independent chain oracle. Only the first link can start without
            // a predecessor, and each step can enable at most one more link.
            assert_eq!(outcome,if blocked {Outcome::Holds}else{Outcome::Violation});
            assert_eq!(trace.is_some(),!blocked);
            if let Some(bytes)=trace {
                let verified=replay(&doc,&bytes,Some(100_000)).unwrap();
                assert_eq!(verified.witness.steps.len(),last+1);
            }
            for limit in [cost-1,cost] {
                let actual=match run(limit) {
                    SafetySelection::Ordinary{report,..}=>report.outcome,
                    SafetySelection::Projection{check,..}=>check.outcome().unwrap(),
                    _=>panic!("unexpected symmetry"),
                };
                assert_eq!(actual,if limit==cost {outcome}else{Outcome::Cutoff});
            }
        }
    }
}

#[test]
fn retry_backlog_preserves_the_preflight_free_boundary() {
    let doc = prepare(include_str!(
        "../../../../examples/retry-backlog/retry_backlog.model"
    ))
    .unwrap();
    for (scenario, complete, old) in [
        ("SharedCapacity", 944, 1443),
        ("ReservedCapacity", 954, 1453),
    ] {
        let discover = |limit| {
            model_workbench::study_discovered_classes(
                &doc,
                scenario,
                "CompletionRequiresAdmission",
                limit,
            )
            .unwrap()
        };
        assert!(matches!(
            discover(498),
            ClassDiscovery::DiscoveryCutoff { work: 498 }
        ));
        assert!(matches!(
            discover(499),
            ClassDiscovery::NoCandidates { work: 499 }
        ));
        for limit in [complete, complete - 1, old - 1, old] {
            let SafetySelection::Ordinary {
                report,
                discovery_work,
                ..
            } = study_safety_selection(
                &doc,
                scenario,
                "CompletionRequiresAdmission",
                limit,
                SafetyGoal::Verdict,
            )
            .unwrap()
            else {
                panic!("expected labeled search")
            };
            assert_eq!(
                report.outcome,
                if limit >= complete {
                    Outcome::Holds
                } else {
                    Outcome::Cutoff
                }
            );
            assert_eq!(discovery_work, 0);
            assert_eq!(report.stats.work, limit.min(complete));
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]
    #[test]
    fn ordered_nesting_does_not_rewalk_the_layout(
        depth in 1..=4usize, flags in 0..=5usize,
    ) {
        let fields=(0..flags).map(|i|format!("var flag{i}: Bool ")).collect::<String>();
        let init=(0..flags).map(|i|format!(" and not flag{i}")).collect::<String>();
        let scan=|count| {
            let sort=(0..count).fold("User".to_owned(),|item,_|format!("Seq<{item}, 1>"));
            let source=format!("model Queue {{
                enum User {{ A, B }}
                var pending: {sort}
                {fields}
                init {{ pending == [] {init} }}
                action hold() when A != B {{ pending := pending }}
                invariant Safe = true
                scenario S {{}}
                check Safe in S
            }}");
            let doc=prepare(&source).unwrap();
            let ClassDiscovery::NoCandidates{work}=model_workbench::study_discovered_classes(
                &doc,"S","Safe",100_000
            ).unwrap() else {panic!("named identities must stay fixed")};
            work
        };
        let work=scan(depth);
        proptest::prop_assert!(work>0);
        proptest::prop_assert_eq!(work,scan(depth+1));
    }
}
