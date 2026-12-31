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
        assert_eq!(work,scan+1);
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
