use model_workbench::{
    DiagnosticKind, Judgement, Outcome, QueryKind, Value, check, check_instance, decode_instance,
    describe, encode_instance, prepare,
};

const SOURCE: &str = r"
model TransferRules {
  const accepted: Bool
  const recorded: Bool
  fact RecordFollowsAcceptance = recorded implies accepted
  invariant RecordIsAuthorized = recorded implies accepted
  invariant AllAcceptancesAreRecorded = accepted implies recorded
  scenario S {}
  check RecordIsAuthorized in S expect holds
  check AllAcceptancesAreRecorded in S expect violation
}
";

#[test]
fn static_claim_returns_only_a_configuration_counterexample() {
    let document = prepare(SOURCE).unwrap();
    let queries = describe(&document).unwrap().queries;
    assert!(
        queries
            .iter()
            .all(|query| query.kind == QueryKind::StructuralInvariant)
    );

    let holds = check(&document, "S", "RecordIsAuthorized", None).unwrap();
    assert_eq!(holds.outcome, Outcome::Holds);
    assert_eq!(holds.judgement(), Some(Judgement::Met));
    assert!(holds.instance.is_none());

    let violation = check(&document, "S", "AllAcceptancesAreRecorded", None).unwrap();
    assert_eq!(violation.outcome, Outcome::Violation);
    assert_eq!(violation.judgement(), Some(Judgement::Met));
    assert!(violation.witness.is_none());
    assert_eq!(violation.stats.transition_work, 0);
    let artifact = encode_instance(&violation).unwrap();
    let pin = decode_instance(&document, &artifact).unwrap();
    assert_eq!(pin.bindings[0].name, "accepted");
    assert_eq!(pin.bindings[0].value, Value::Bool(true));
    assert_eq!(pin.bindings[1].name, "recorded");
    assert_eq!(pin.bindings[1].value, Value::Bool(false));
    let checked = check_instance(&document, "S", "AllAcceptancesAreRecorded", &pin, None).unwrap();
    assert_eq!(checked.outcome, Outcome::Violation);
    assert_eq!(checked.instance.as_ref(), Some(&pin));
    assert_eq!(
        check_instance(&document, "S", "RecordIsAuthorized", &pin, None)
            .unwrap()
            .outcome,
        Outcome::Holds
    );
}

#[test]
fn no_admissible_arrangement_and_cutoff_do_not_count_as_holds() {
    let document = prepare(SOURCE).unwrap();
    assert_eq!(
        check(&document, "S", "RecordIsAuthorized", Some(0))
            .unwrap()
            .outcome,
        Outcome::Cutoff,
    );
    let inconsistent = SOURCE.replace("recorded implies accepted", "false");
    let document = prepare(&inconsistent).unwrap();
    assert_eq!(
        check(&document, "S", "RecordIsAuthorized", None)
            .unwrap_err()
            .kind,
        DiagnosticKind::NoInstance,
    );
}

#[test]
fn behavioral_model_still_requires_initialization() {
    for declaration in ["var busy: Bool", "action advance() where { true }"] {
        let source = SOURCE.replace(
            "  const accepted",
            &format!("  {declaration}\n  const accepted"),
        );
        let document = prepare(&source).unwrap();
        let result = check(&document, "S", "RecordIsAuthorized", None).unwrap_err();
        assert!(result.message.contains("missing init"), "{result}");
    }
}

#[test]
fn scenario_comparison_accepts_only_universal_structural_queries() {
    let source = SOURCE.replace(
        "  scenario S {}",
        "  scenario S {}\n  scenario Bound extends S { bind recorded = true }\n  predicate Candidate = true\n  find instance Candidate in S\n  check AllAcceptancesAreRecorded in Bound",
    );
    let document = prepare(&source).unwrap();
    let compare = |scenario, property| {
        model_workbench::check_scenario_selection(
            &document,
            scenario,
            property,
            &Default::default(),
        )
    };
    for (scenario, expected) in [("S", Outcome::Violation), ("Bound", Outcome::Holds)] {
        let side = compare(scenario, "AllAcceptancesAreRecorded");
        assert!(side.inputs.is_some());
        let report = side.result.unwrap();
        assert_eq!(report.outcome, expected);
        assert!(report.witness.is_none());
        assert_eq!(report.stats.states, 0);
    }
    assert_eq!(
        compare("S", "Candidate").result.unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
}

#[test]
fn explicit_initialization_keeps_a_stateless_model_behavioral() {
    let source = SOURCE.replace(
        "  scenario S {}",
        "  init { true }
  scenario S {}",
    );
    let document = prepare(&source).unwrap();
    assert!(
        describe(&document)
            .unwrap()
            .queries
            .iter()
            .all(|query| query.kind == QueryKind::Invariant)
    );
    let report = check(&document, "S", "AllAcceptancesAreRecorded", None).unwrap();
    assert_eq!(report.outcome, Outcome::Violation);
    assert!(report.witness.is_some());
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn owned_universal_results_match_ordinary_structural_checks() {
    use std::num::NonZeroU64;

    use model_workbench::satisfiability::{OwnedStructuralAnswer, compile, solve_owned};

    for (fact, invariant, expected) in [
        ("true", "ready", Some(Outcome::Violation)),
        ("ready", "ready", Some(Outcome::Holds)),
        ("false", "ready", None),
    ] {
        let document = prepare(&format!(
            "model Arrangement {{
                const ready: Bool
                fact Legal = {fact}
                invariant Valid = {invariant}
                scenario S {{}}
                check Valid in S
            }}"
        ))
        .unwrap();
        let ordinary = check(&document, "S", "Valid", None);
        let work = NonZeroU64::new(10_000).unwrap();
        let owned = solve_owned(&document, "S", "Valid", work, None).unwrap();
        match expected {
            Some(Outcome::Violation) => {
                let OwnedStructuralAnswer::Violation { assignment } = owned else {
                    panic!("expected a checked violating arrangement");
                };
                let formula = compile(&document, "S", "Valid").unwrap();
                assert_eq!(
                    formula.verify_match(&document, &assignment, None).unwrap(),
                    Outcome::Violation
                );
            }
            Some(Outcome::Holds) => assert_eq!(owned, OwnedStructuralAnswer::Holds),
            None => assert_eq!(owned, OwnedStructuralAnswer::NoAdmissibleConfiguration),
            _ => unreachable!(),
        }
        if let Some(expected) = expected {
            assert_eq!(ordinary.unwrap().outcome, expected);
            assert_eq!(
                solve_owned(&document, "S", "Valid", work, Some(0)).unwrap(),
                OwnedStructuralAnswer::Cutoff
            );
        } else {
            assert_eq!(ordinary.unwrap_err().kind, DiagnosticKind::NoInstance);
        }
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn an_owned_universal_hold_requires_both_search_phases_to_finish() {
    use std::num::NonZeroU64;

    use model_workbench::satisfiability::{OwnedStructuralAnswer, solve_owned};

    let document = prepare(
        "model Arrangement {
            const ready: Bool
            invariant Valid = true
            scenario S {}
            check Valid in S
        }",
    )
    .unwrap();
    // Target needs four charges to see the conflicting unit clauses. Facts
    // need four as well to process the truth unit and scan both variables.
    for (budget, expected) in [
        (6, OwnedStructuralAnswer::Cutoff),
        (7, OwnedStructuralAnswer::Cutoff),
        (8, OwnedStructuralAnswer::Holds),
    ] {
        assert_eq!(
            solve_owned(
                &document,
                "S",
                "Valid",
                NonZeroU64::new(budget).unwrap(),
                None
            )
            .unwrap(),
            expected
        );
    }
}

#[test]
fn universal_compilation_preserves_fallback_for_partial_expressions() {
    let document = prepare(
        "model Arrangement {
            const values: Seq<Bool,1>
            invariant Valid = head(values)
            scenario S { bind values = [] }
            check Valid in S
        }",
    )
    .unwrap();
    assert_eq!(
        model_workbench::satisfiability::compile(&document, "S", "Valid")
            .err()
            .unwrap()
            .kind,
        DiagnosticKind::Unsupported
    );
    assert_eq!(
        check(&document, "S", "Valid", None).unwrap_err().kind,
        DiagnosticKind::Evaluation
    );
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn the_requested_selector_reaches_both_owned_search_phases() {
    use std::num::NonZeroU64;

    use model_workbench::satisfiability::{
        OwnedLearningMode, OwnedStructuralAnswer, solve_owned_with_mode,
    };

    for (claim, scan_work, indexed_work) in [("true", 8, 10), ("false", 11, 13)] {
        let document = prepare(&format!(
            "model Arrangement {{
                const ready: Bool
                invariant Valid = {claim}
                scenario S {{}}
                check Valid in S
            }}"
        ))
        .unwrap();

        let solve = |work, mode| {
            solve_owned_with_mode(
                &document,
                "S",
                "Valid",
                NonZeroU64::new(work).unwrap(),
                None,
                mode,
            )
            .unwrap()
        };
        let expected = solve(scan_work, OwnedLearningMode::Scan);
        if claim == "true" {
            assert_eq!(expected, OwnedStructuralAnswer::Holds);
        } else {
            assert!(matches!(expected, OwnedStructuralAnswer::Violation { .. }));
        }
        assert_eq!(solve(scan_work, OwnedLearningMode::MinimizedScan), expected);
        for mode in [
            OwnedLearningMode::Indexed,
            OwnedLearningMode::MinimizedIndexed,
        ] {
            assert_eq!(solve(scan_work, mode), OwnedStructuralAnswer::Cutoff);
            assert_eq!(solve(indexed_work, mode), expected);
        }
    }
}
