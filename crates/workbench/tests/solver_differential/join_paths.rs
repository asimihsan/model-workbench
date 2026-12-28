//! A joined pair is present if any compatible pair of input rows is present.

use std::fmt::Write as _;

use model_workbench::{
    CheckOptions, Outcome, SolverEngine, SolverEvidence, SolverMode, SolverVerdict, check_instance,
    check_with_verified_solver, prepare, satisfiability::StructuralProofPhase,
};
use proptest::{prelude::*, test_runner::TestCaseResult};

fn source(hubs: usize, left: u8, right: u8, wide: bool, require_path: bool) -> String {
    let scope = match hubs {
        0 => "exactly 0",
        1 => "{h0}",
        2 => "{h0, h1}",
        _ => unreachable!("the oracle has two hubs"),
    };
    let mut ingress_facts = String::new();
    for hub in 0..hubs {
        let member = format!("(alice, h{hub}) in ingress");
        let constraint = if super::contains(left, hub) {
            member
        } else {
            format!("not ({member})")
        };
        writeln!(ingress_facts, "fact Ingress{hub} = {constraint}").unwrap();
    }
    let egress = (0..hubs)
        .filter(|hub| super::contains(right, *hub))
        .map(|hub| format!("(h{hub}, report)"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut free_axes = String::new();
    if wide {
        for index in 0..13 {
            writeln!(free_axes, "const unused{index}: Bool").unwrap();
        }
    }
    let path_fact = if require_path {
        "fact RequirePath = (alice, report) in ingress.egress"
    } else {
        ""
    };
    // Constrain ingress with facts so its rows remain symbolic in the
    // join. Egress is supplied as a fixed binding.
    format!(
        "model Publication {{
            sig Editor
            sig Hub
            sig Document
            const ingress: Rel<Editor, Hub>
            const egress: Rel<Hub, Document>
            {free_axes}
            {ingress_facts}
            {path_fact}
            predicate HasPath = (alice, report) in ingress.egress
            invariant Blocked = not HasPath
            scenario S {{
                scope Editor = {{alice}}
                scope Hub = {scope}
                scope Document = {{report}}
                bind egress = {{{egress}}}
            }}
            find instance HasPath in S
            check Blocked in S
        }}"
    )
}

fn verify(hubs: usize, left: u8, right: u8, require_path: bool) -> TestCaseResult {
    let has_path = (0..hubs).any(|hub| super::contains(left, hub) && super::contains(right, hub));
    let legal = !require_path || has_path;
    let small = prepare(&source(hubs, left, right, false, require_path)).unwrap();
    let wide = prepare(&source(hubs, left, right, true, require_path)).unwrap();
    let options = CheckOptions {
        work_limit: Some(1_000_000),
        ..CheckOptions::default()
    };

    for (property, positive, negative) in [
        ("HasPath", Outcome::InstanceFound, Outcome::InstanceNotFound),
        ("Blocked", Outcome::Violation, Outcome::Holds),
    ] {
        let expected = if has_path { positive } else { negative };
        for (document, mode, engine) in [
            (&small, SolverMode::Exhaustive, SolverEngine::Exhaustive),
            (&small, SolverMode::Owned, SolverEngine::Owned),
            (&wide, SolverMode::Auto, SolverEngine::Owned),
        ] {
            let report =
                check_with_verified_solver(document, "S", property, &options, Some(mode)).unwrap();
            prop_assert_eq!(report.solver.selected, engine);
            let verdict = if legal {
                SolverVerdict::Query(expected)
            } else {
                SolverVerdict::NoAdmissibleConfiguration
            };
            prop_assert_eq!(report.verdict(), verdict);
            if !legal {
                prop_assert!(report.instance().is_none());
            } else if has_path || engine == SolverEngine::Owned {
                let binding = report
                    .instance()
                    .expect("typed witness or admissible configuration");
                let replay =
                    check_instance(document, "S", property, binding, options.work_limit).unwrap();
                prop_assert_eq!(replay.outcome, expected);
            }
            if engine == SolverEngine::Owned {
                let SolverEvidence::VerifiedOwned(report) = report.evidence else {
                    panic!("expected verified structural SAT evidence");
                };
                let phase = if !legal {
                    Some(StructuralProofPhase::Facts)
                } else if !has_path {
                    Some(StructuralProofPhase::Target)
                } else {
                    None
                };
                prop_assert_eq!(
                    report
                        .evidence
                        .contradiction
                        .as_ref()
                        .map(|proof| proof.phase),
                    phase,
                );
                prop_assert_eq!(
                    report.evidence.proof_verification.is_some(),
                    phase.is_some()
                );
            }
        }
    }
    Ok(())
}

#[test]
fn alternate_join_paths_do_not_require_every_intermediate_hub() {
    for (hubs, left, right) in [
        (0, 0, 0),
        (1, 1, 1),
        (2, 0b01, 0b10),
        (2, 0b01, 0b11),
        (2, 0b10, 0b11),
        (2, 0b11, 0b11),
    ] {
        verify(hubs, left, right, false).unwrap();
    }
}

#[test]
fn a_required_path_through_disjoint_hubs_makes_facts_inconsistent() {
    verify(2, 0b01, 0b10, true).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]
    #[test]
    fn symbolic_ingress_matches_finite_join(
        hubs in 0usize..=2,
        left in 0u8..4,
        right in 0u8..4,
    ) {
        verify(hubs, left, right, false)?;
    }
}
