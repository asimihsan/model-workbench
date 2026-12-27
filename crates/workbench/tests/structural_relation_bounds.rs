//! Differential controls for the opt-in relation upper-bound compiler.

#![cfg(feature = "instrumentation")]

use std::collections::BTreeSet;

use model_workbench::{
    DiagnosticKind, Document, Outcome, prepare,
    satisfiability::{StructuralFormula, compile, compile_with_relation_upper_bound},
};
use model_workbench_core::Value;

const SOURCE: &str = include_str!("fixtures/sparse_routing.model");

fn outcomes(
    document: &Document,
    formula: &StructuralFormula,
) -> (BTreeSet<Vec<Value>>, BTreeSet<Vec<Value>>) {
    assert!(
        formula.variables < 18,
        "exhaustive Boolean control must stay small"
    );
    let mut facts = BTreeSet::new();
    let mut matches = BTreeSet::new();
    for bits in 0..(1_u32 << formula.variables) {
        let assignment: Vec<_> = (0..formula.variables)
            .map(|bit| bits & (1 << bit) != 0)
            .collect();
        let Some(values) = formula.decode_values(&assignment, false) else {
            continue;
        };
        let target = formula.decode_values(&assignment, true).is_some();
        let verification = formula
            .verify_configuration(document, &assignment, None, target)
            .unwrap();
        assert_eq!(
            verification.outcome,
            if target {
                Outcome::InstanceFound
            } else {
                Outcome::InstanceNotFound
            }
        );
        if target {
            assert!(matches.insert(values.clone()));
        }
        assert!(facts.insert(values));
    }
    (facts, matches)
}

#[test]
fn sparse_relation_preserves_labeled_designs_and_replays_large_witnesses() {
    let document = prepare(SOURCE).unwrap();
    for (property, count) in [
        ("AnyDesign", 16),
        ("EmptyDesign", 0),
        ("WrongWorker", 0),
        ("IncludeOptional", 8),
    ] {
        let reference = compile(&document, "Small", property).unwrap();
        let small = compile_with_relation_upper_bound(&document, "Small", property).unwrap();
        let large = compile_with_relation_upper_bound(&document, "Large", property).unwrap();
        assert!(small.variables < reference.variables);
        let small = outcomes(&document, &small);
        assert_eq!(small, outcomes(&document, &reference));
        assert_eq!((small.0.len(), small.1.len()), (16, count));
        let large = outcomes(&document, &large);
        assert_eq!((large.0.len(), large.1.len()), (16, count));
    }
    assert!(
        matches!(compile(&document, "Large", "AnyDesign"), Err(error)
            if error.kind == DiagnosticKind::Cutoff)
    );
    let contradiction =
        compile_with_relation_upper_bound(&document, "Contradictory", "AnyDesign").unwrap();
    assert_eq!(
        outcomes(&document, &contradiction),
        (BTreeSet::new(), BTreeSet::new())
    );
}

#[test]
fn an_empty_bound_allocates_no_free_relation_bits() {
    let source = SOURCE
        .replace(
            "fact RequiredRoute = (r00, w00) in routes",
            "fact RequiredRoute = true",
        )
        .replace(
            "bind permitted = {(r00, w00), (r01, w01), (r04, w04), (r01, w00), (r04, w00)}",
            "bind permitted = {}",
        );
    let document = prepare(&source).unwrap();
    let bounded = compile_with_relation_upper_bound(&document, "Small", "EmptyDesign").unwrap();
    let ordinary = compile(&document, "Small", "EmptyDesign").unwrap();
    assert_eq!(bounded.variables, 1);
    assert_eq!(
        outcomes(&document, &bounded),
        outcomes(&document, &ordinary)
    );
    assert_eq!(outcomes(&document, &bounded).1.len(), 1);
}

#[test]
fn bounds_decline_reversed_and_conditional_facts() {
    for fact in [
        "subset(permitted, routes)",
        "subset(routes, permitted) or (r00, w01) in routes",
    ] {
        let document = prepare(&SOURCE.replace("subset(routes, permitted)", fact)).unwrap();
        let ordinary = compile(&document, "Small", "WrongWorker").unwrap();
        let experiment =
            compile_with_relation_upper_bound(&document, "Small", "WrongWorker").unwrap();
        assert_eq!(ordinary.clauses, experiment.clauses);
        assert_eq!(ordinary.target, experiment.target);
        assert_eq!(ordinary.variables, experiment.variables);
        assert!(!outcomes(&document, &experiment).1.is_empty());
    }
}

#[test]
fn a_later_bound_cannot_erase_an_earlier_join_node_limit() {
    // A nonempty bridge yields 625 six-field rows, or 4,376 value nodes.
    let document = prepare(
        "model OrderedBounds {
            enum Hub { H }
            enum Label { A, B, C, D, E }
            const bridge: Rel<Hub, Hub>
            const permitted: Rel<Hub, Hub>
            const spokes: Rel<Hub, Label, Hub>
            fact JoinMustBeEmpty = bridge.spokes.spokes.spokes.spokes == {}
            fact Bound = subset(bridge, permitted)
            predicate Impossible = false
            scenario S {
              bind spokes = {(H, A, H), (H, B, H), (H, C, H), (H, D, H), (H, E, H)}
              bind permitted = {}
            }
            find instance Impossible in S
        }",
    )
    .unwrap();
    for compiler in [compile, compile_with_relation_upper_bound] {
        let Err(error) = compiler(&document, "S", "Impossible") else {
            panic!("later bound suppressed the earlier join limit");
        };
        assert_eq!(error.kind, DiagnosticKind::Cutoff);
        assert!(error.message.contains("value node limit"));
    }
}

#[test]
fn bounded_search_does_not_hide_an_unsupported_partial_branch() {
    let source = SOURCE
        .replace(
            "const routes:",
            "const empty: Seq<Bool, 1>\n  const routes:",
        )
        .replace(
            "predicate AnyDesign = true",
            "predicate AnyDesign = if (r00, w01) in routes then head(empty) else true",
        )
        .replace("bind permitted =", "bind empty = []\n    bind permitted =");
    let document = prepare(&source).unwrap();
    for compiler in [compile, compile_with_relation_upper_bound] {
        let Err(error) = compiler(&document, "Small", "AnyDesign") else {
            panic!("uncertified partial branch should be rejected");
        };
        assert_eq!(error.kind, DiagnosticKind::Unsupported);
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn sparse_proof_replay_binds_the_formula_and_phase() {
    use model_workbench::satisfiability::StructuralProofPhase::{Facts, Target};
    use std::num::NonZeroU64;

    let document = prepare(SOURCE).unwrap();
    for (scenario, property, phase) in [
        ("Small", "WrongWorker", Target),
        ("Large", "WrongWorker", Target),
        ("Contradictory", "AnyDesign", Facts),
    ] {
        let formula = compile_with_relation_upper_bound(&document, scenario, property).unwrap();
        let proof = formula
            .certify_phase(phase, NonZeroU64::new(500_000).unwrap(), 500_000)
            .unwrap()
            .unwrap();
        assert_eq!(
            formula
                .replay_proof(&proof.artifact, phase, 500_000)
                .unwrap()
                .used,
            proof.checker.used
        );
        if let Ok(ordinary) = compile(&document, scenario, property) {
            assert!(
                ordinary
                    .replay_proof(&proof.artifact, phase, 500_000)
                    .is_err()
            );
        }
    }
}
