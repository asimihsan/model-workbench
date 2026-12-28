use model_workbench::{
    CheckOptions, DiagnosticKind, GenerationMode, Outcome, SolverEngine, SolverEvidence,
    SolverMode, SolverSelectionReason, SolverVerdict, check_with_options, check_with_solver,
    prepare,
};

const SOURCE: &str = "model Routing {
    sig Worker
    const selected: Worker
    const ready: Bool
    fact Legal = ready
    invariant Safe = ready
    scenario S { scope Worker = {alice, bob} bind selected = alice }
    check Safe in S expect holds
}";

#[test]
fn exhaustive_selection_preserves_the_existing_report_and_options() {
    let document = prepare(SOURCE).unwrap();
    let options = CheckOptions {
        generation: GenerationMode::Generic,
        ..CheckOptions::default()
    };
    let ordinary = check_with_options(&document, "S", "Safe", &options).unwrap();
    for (requested, reason) in [
        (None, SolverSelectionReason::Default),
        (
            Some(SolverMode::Exhaustive),
            SolverSelectionReason::Explicit,
        ),
    ] {
        let checked = check_with_solver(&document, "S", "Safe", &options, requested).unwrap();
        assert_eq!(checked.solver.requested, requested);
        assert_eq!(checked.solver.selected, SolverEngine::Exhaustive);
        assert_eq!(checked.source_sha256, document.source_sha256());
        assert_eq!(checked.solver.reason, reason);
        assert_eq!(checked.selection(), &ordinary.selection);
        assert_eq!(checked.expectation(), ordinary.expectation);
        assert_eq!(checked.instance(), ordinary.instance.as_ref());
        assert_eq!(checked.verdict(), SolverVerdict::Query(ordinary.outcome));
        let SolverEvidence::Exhaustive(report) = checked.evidence else {
            panic!("expected exhaustive evidence")
        };
        assert_eq!(report.outcome, Outcome::Holds);
        assert_eq!(report.stats, ordinary.stats);
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn owned_results_preserve_the_exact_query_and_typed_binding() {
    use model_workbench::satisfiability::OwnedStructuralAnswer;

    let document = prepare(SOURCE).unwrap();
    let options = CheckOptions::default();
    let ordinary = check_with_options(&document, "S", "Safe", &options).unwrap();
    let check = |options: &CheckOptions| {
        check_with_solver(&document, "S", "Safe", options, Some(SolverMode::Owned))
    };
    let checked = check(&options).unwrap();
    assert_eq!(checked.solver.requested, Some(SolverMode::Owned));
    assert_eq!(checked.solver.selected, SolverEngine::Owned);
    assert_eq!(checked.source_sha256, document.source_sha256());
    assert_eq!(checked.solver.reason, SolverSelectionReason::Explicit);
    assert_eq!(checked.selection(), &ordinary.selection);
    assert_eq!(checked.expectation(), ordinary.expectation);
    let binding = checked.instance().unwrap();
    assert_eq!(binding.scope, checked.selection().scope);
    assert_eq!(binding.bindings[0], checked.selection().bindings[0]);
    let SolverEvidence::Owned(report) = checked.evidence else {
        panic!("expected owned evidence")
    };
    assert_eq!(report.answer, OwnedStructuralAnswer::Holds);
    assert!(report.evidence.facts.is_some());

    let cutoff = check(&CheckOptions {
        work_limit: Some(0),
        ..options.clone()
    })
    .unwrap();
    assert_eq!(cutoff.work_limit, 0);
    let SolverEvidence::Owned(report) = cutoff.evidence else {
        panic!("expected owned evidence")
    };
    assert_eq!(report.answer, OwnedStructuralAnswer::Cutoff);
    assert!(report.evidence.instance.is_none());
    assert!(report.evidence.target.is_none());

    let diagnostic = check(&CheckOptions {
        generation: GenerationMode::Generic,
        ..options
    })
    .unwrap_err();
    assert_eq!(diagnostic.kind, DiagnosticKind::Unsupported);
}

#[cfg(not(feature = "owned-structural-solver"))]
#[test]
fn a_feature_disabled_build_rejects_an_explicit_owned_request() {
    let document = prepare(SOURCE).unwrap();
    let error = check_with_solver(
        &document,
        "S",
        "Safe",
        &CheckOptions::default(),
        Some(SolverMode::Owned),
    )
    .unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Unsupported);
    let automatic = check_with_solver(
        &document,
        "S",
        "Safe",
        &CheckOptions::default(),
        Some(SolverMode::Auto),
    )
    .unwrap();
    assert_eq!(automatic.solver.selected, SolverEngine::Exhaustive);
    assert_eq!(
        automatic.solver.reason,
        SolverSelectionReason::SolverUnavailable
    );
    assert_eq!(automatic.verdict(), SolverVerdict::Query(Outcome::Holds));

    let contradictory =
        prepare(&SOURCE.replace("fact Legal = ready", "fact Legal = false")).unwrap();
    let automatic = check_with_solver(
        &contradictory,
        "S",
        "Safe",
        &CheckOptions::default(),
        Some(SolverMode::Auto),
    )
    .unwrap();
    assert_eq!(
        automatic.solver.reason,
        SolverSelectionReason::SolverUnavailable
    );
    assert_eq!(
        automatic.verdict(),
        SolverVerdict::NoAdmissibleConfiguration
    );
}

#[cfg(feature = "owned-structural-solver")]
mod automatic;

#[cfg(feature = "owned-structural-solver")]
#[test]
fn shared_entry_point_keeps_empty_facts_distinct_from_violations() {
    use model_workbench::satisfiability::OwnedStructuralAnswer;

    for (fact, expected) in [("true", Some(Outcome::Violation)), ("false", None)] {
        let document =
            prepare(&SOURCE.replace("fact Legal = ready", &format!("fact Legal = {fact}")))
                .unwrap();
        let check =
            |mode| check_with_solver(&document, "S", "Safe", &CheckOptions::default(), Some(mode));
        let owned = check(SolverMode::Owned).unwrap();
        let SolverEvidence::Owned(report) = owned.evidence else {
            panic!("expected owned evidence")
        };
        if let Some(outcome) = expected {
            let ordinary = check(SolverMode::Exhaustive).unwrap();
            let SolverEvidence::Exhaustive(ordinary) = ordinary.evidence else {
                panic!("expected exhaustive evidence")
            };
            assert_eq!(ordinary.outcome, outcome);
            assert!(matches!(
                report.answer,
                OwnedStructuralAnswer::Violation { .. }
            ));
            let instance = report.evidence.instance.unwrap();
            assert_eq!(
                model_workbench::check_instance(&document, "S", "Safe", &instance, None)
                    .unwrap()
                    .outcome,
                outcome,
            );
        } else {
            assert_eq!(
                check(SolverMode::Exhaustive).unwrap_err().kind,
                DiagnosticKind::NoInstance
            );
            assert_eq!(
                report.answer,
                OwnedStructuralAnswer::NoAdmissibleConfiguration
            );
            assert!(report.evidence.instance.is_none());
        }
    }
}

#[cfg(feature = "owned-structural-solver")]
#[path = "solver_differential/mod.rs"]
mod solver_differential;
