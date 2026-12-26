use model_workbench::{DiagnosticKind, Outcome, check, prepare, satisfiability};

#[test]
fn clauses_distinguish_admissibility_from_matching() {
    for (fact, target, expected_counts) in [
        ("false", "true", (0, 0)),
        ("flags[true]", "not flags[true]", (2, 0)),
        ("flags[true]", "not flags[false]", (2, 1)),
        ("true", "all b in Bool: flags[b]", (4, 1)),
    ] {
        let document = prepare(&format!(
            "model Finite {{
                const flags: TotalMap<Bool,Bool>
                fact Allowed = {fact}
                predicate Target = {target}
                scenario S {{}}
                find instance Target in S
             }}"
        ))
        .unwrap();
        let formula = satisfiability::compile(&document, "S", "Target").unwrap();
        assert!(formula.variables <= 8, "tiny exhaustive control");
        let mut counts = (0, 0);
        for mask in 0..(1_u32 << formula.variables) {
            let assignment: Vec<_> = (0..formula.variables)
                .map(|bit| mask & (1 << bit) != 0)
                .collect();
            counts.0 += usize::from(formula.decode_values(&assignment, false).is_some());
            let matches = formula.decode_values(&assignment, true).is_some();
            counts.1 += usize::from(matches);
            let checked = formula.verify_match(&document, &assignment, None);
            if matches {
                assert_eq!(checked.unwrap(), Outcome::InstanceFound);
                assert_eq!(
                    formula
                        .verify_match(&document, &assignment, Some(0))
                        .unwrap(),
                    Outcome::Cutoff
                );
            } else {
                assert_eq!(checked.unwrap_err().kind, DiagnosticKind::Input);
            }
        }
        assert_eq!(counts, expected_counts, "{fact}; {target}");
        let ordinary = check(&document, "S", "Target", None).map(|report| report.outcome);
        match expected_counts {
            (0, _) => assert_eq!(ordinary.unwrap_err().kind, DiagnosticKind::NoInstance),
            (_, 0) => assert_eq!(ordinary.unwrap(), Outcome::InstanceNotFound),
            _ => assert_eq!(ordinary.unwrap(), Outcome::InstanceFound),
        }
    }
}

#[test]
fn oversized_values_do_not_become_definitive_clause_answers() {
    for source in [
        "model LargeMap {
            sig Key enum Only { One }
            const m: TotalMap<Key,Only>
            predicate Target = true
            scenario S { scope Key = exactly 2048 }
            find instance Target in S
        }",
        "model LargeRecord {
            sig Key enum Only { One }
            const m: TotalMap<Key,Only>
            record Pair { a: TotalMap<Key,Only> b: TotalMap<Key,Only> }
            fn ignore(p: Pair): Bool = false
            predicate Target = ignore(Pair { a: m, b: m })
            scenario S { scope Key = exactly 1024 }
            find instance Target in S
        }",
    ] {
        let document = prepare(source).unwrap();
        assert_eq!(
            satisfiability::compile(&document, "S", "Target")
                .err()
                .unwrap()
                .kind,
            DiagnosticKind::Cutoff,
        );
    }
}

#[test]
fn a_late_empty_relation_column_eliminates_the_whole_product() {
    let document = prepare(
        "model EmptyRelation {
            sig A sig B sig Empty const edges: Rel<A,B,Empty>
            predicate Target = true
            scenario S { scope A = exactly 65 scope B = exactly 65 scope Empty = exactly 0 }
            find instance Target in S
        }",
    )
    .unwrap();
    let formula = satisfiability::compile(&document, "S", "Target").unwrap();
    assert_eq!(formula.variables, 1);
    assert_eq!(
        formula.verify_match(&document, &[true], None).unwrap(),
        Outcome::InstanceFound
    );
}

#[test]
fn clause_input_preserves_relations_beyond_the_ordinal_axis_limit() {
    for rows in [4, 8] {
        let source = format!(
            "model LargeAxis {{
                sig A sig B const edges: Rel<A,B>
                predicate Target = true
                scenario S {{ scope A = exactly {rows} scope B = exactly 8 }}
                find instance Target in S
            }}"
        );
        let document = prepare(&source).unwrap();
        let ordinary = check(&document, "S", "Target", None).unwrap_err();
        assert_eq!(ordinary.kind, DiagnosticKind::Unsupported);
        let formula = satisfiability::compile(&document, "S", "Target").unwrap();
        assert_eq!(formula.variables, 1 + 8 * rows);
        let bits = vec![true; formula.variables as usize];
        let values = formula.decode_values(&bits, true).unwrap();
        let [relation] = values.as_slice() else {
            panic!("expected one relation");
        };
        let model_workbench_core::ValueRef::Set(tuples) = relation.kind() else {
            panic!("expected a set of tuples");
        };
        assert_eq!(tuples.len(), (8 * rows) as usize);
        let selected = if rows == 4 {
            vec![0, 31]
        } else {
            vec![0, 31, 32, 63]
        };
        let mut sparse = vec![false; bits.len()];
        sparse[0] = true;
        for &index in &selected {
            sparse[1 + index] = true;
        }
        let sparse_values = formula.decode_values(&sparse, true).unwrap();
        let model_workbench_core::ValueRef::Set(decoded) = sparse_values[0].kind() else {
            panic!("expected a sparse relation");
        };
        let expected: Vec<_> = selected
            .into_iter()
            .map(|index| {
                use model_workbench_core::Value;
                Value::Record(vec![
                    Value::Atom("A".into(), index / 8),
                    Value::Atom("B".into(), index % 8),
                ])
            })
            .collect();
        assert_eq!(decoded.iter().cloned().collect::<Vec<_>>(), expected);
        #[cfg(feature = "owned-structural-solver")]
        {
            use std::num::NonZeroU64;
            let full_relation = prepare(&source.replace(
                "predicate Target = true",
                "predicate Target = all a in A: all b in B: (a,b) in edges",
            ))
            .unwrap();
            let solved = satisfiability::solve_owned(
                &full_relation,
                "S",
                "Target",
                NonZeroU64::new(50_000).unwrap(),
                None,
            )
            .unwrap();
            let satisfiability::OwnedStructuralAnswer::Match { assignment } = solved else {
                panic!("the owned solver did not match the full relation");
            };
            let formula = satisfiability::compile(&full_relation, "S", "Target").unwrap();
            let values = formula.decode_values(&assignment, true).unwrap();
            let model_workbench_core::ValueRef::Set(decoded) = values[0].kind() else {
                panic!("expected a solved relation");
            };
            assert_eq!(decoded.len(), (8 * rows) as usize);
        }

        assert_eq!(
            formula.verify_match(&document, &bits, None).unwrap(),
            Outcome::InstanceFound
        );
    }
}

#[test]
fn grounded_membership_uses_each_relation_tuple_directly() {
    let document = prepare(
        "model Routes {
            sig Request sig Service sig Zone
            const routes: Rel<Request,Service,Zone>
            predicate Complete =
                all r in Request: all s in Service: all z in Zone: (r,s,z) in routes
            scenario S {
                scope Request = exactly 8
                scope Service = exactly 8
                scope Zone = exactly 8
            }
            find instance Complete in S
         }",
    )
    .unwrap();
    let formula = satisfiability::compile(&document, "S", "Complete").unwrap();
    assert!(formula.variables >= 513);
    let all_routes = vec![true; formula.variables as usize];
    assert_eq!(
        formula.verify_match(&document, &all_routes, None).unwrap(),
        Outcome::InstanceFound
    );
    let mut missing_route = all_routes;
    missing_route[512] = false;
    assert!(formula.decode_values(&missing_route, true).is_none());
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn owned_solver_preserves_all_three_structural_answers() {
    use std::num::NonZeroU64;

    use satisfiability::{OwnedStructuralAnswer, solve_owned};

    for (fact, target, ordinary) in [
        ("false", "true", None),
        ("flag", "not flag", Some(Outcome::InstanceNotFound)),
        ("flag", "flag", Some(Outcome::InstanceFound)),
    ] {
        let document = prepare(&format!(
            "model SolverComparison {{
                const flag: Bool
                fact Allowed = {fact}
                predicate Target = {target}
                scenario S {{}}
                find instance Target in S
             }}"
        ))
        .unwrap();
        let work = NonZeroU64::new(10_000).unwrap();
        let answer = solve_owned(&document, "S", "Target", work, None).unwrap();
        match ordinary {
            None => assert_eq!(answer, OwnedStructuralAnswer::NoAdmissibleConfiguration),
            Some(Outcome::InstanceFound) => {
                assert!(matches!(answer, OwnedStructuralAnswer::Match { .. }));
                assert_eq!(
                    solve_owned(&document, "S", "Target", work, Some(0)).unwrap(),
                    OwnedStructuralAnswer::Cutoff
                );
            }
            Some(Outcome::InstanceNotFound) => {
                assert_eq!(answer, OwnedStructuralAnswer::NoMatch);
                // Each phase needs six work units. The odd budget gives
                // the target six, leaving the facts phase one unit short.
                for (budget, expected) in [
                    (11, OwnedStructuralAnswer::Cutoff),
                    (12, OwnedStructuralAnswer::NoMatch),
                ] {
                    assert_eq!(
                        solve_owned(
                            &document,
                            "S",
                            "Target",
                            NonZeroU64::new(budget).unwrap(),
                            None,
                        )
                        .unwrap(),
                        expected
                    );
                }
                assert_eq!(
                    solve_owned(&document, "S", "Target", NonZeroU64::MIN, None).unwrap(),
                    OwnedStructuralAnswer::Cutoff
                );
                assert_eq!(
                    solve_owned(&document, "S", "Target", work, Some(0)).unwrap(),
                    OwnedStructuralAnswer::Cutoff
                );
            }
            _ => unreachable!(),
        }
        let checked = check(&document, "S", "Target", None);
        if let Some(outcome) = ordinary {
            assert_eq!(checked.unwrap().outcome, outcome);
        } else {
            assert_eq!(checked.unwrap_err().kind, DiagnosticKind::NoInstance);
        }
    }
}

#[test]
fn structural_invariant_targets_its_negated_claim() {
    let document = prepare(
        "model Arrangement {
            const ready: Bool
            invariant Valid = ready
            scenario S {}
            check Valid in S
        }",
    )
    .unwrap();
    let formula = satisfiability::compile(&document, "S", "Valid").unwrap();
    assert_eq!(
        formula
            .verify_match(&document, &[true, false], None)
            .unwrap(),
        Outcome::Violation
    );
    assert!(
        formula
            .verify_match(&document, &[true, true], None)
            .is_err()
    );
}
