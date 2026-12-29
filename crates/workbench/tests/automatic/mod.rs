use std::fmt::Write;

use super::*;
use model_workbench::satisfiability::{StructuralProofPhase, VerifiedStructuralCutoff};

fn source(free: usize, extra: &str, expression: &str) -> String {
    let mut source = "model Routing {\n const flag: Bool\n fact Legal = flag\n".to_owned();
    for index in 0..free {
        writeln!(source, "const c{index}: Bool").unwrap();
    }
    write!(
        source,
        "{extra}\n invariant Safe = {expression}
         scenario S {{}}
         check Safe in S expect holds
    }}"
    )
    .unwrap();
    source
}

#[test]
fn the_candidate_threshold_is_stable_and_owned_results_are_independently_checked() {
    let opts = CheckOptions::default();
    let choose = |doc: &model_workbench::Document, options: &CheckOptions| {
        check_with_solver(doc, "S", "Safe", options, Some(SolverMode::Auto)).unwrap()
    };
    let small = prepare(&source(11, "", "flag")).unwrap();
    let baseline = choose(&small, &opts);
    assert_eq!(baseline.solver.selected, SolverEngine::Exhaustive);
    assert_eq!(
        baseline.solver.reason,
        SolverSelectionReason::SmallSearchSpace
    );

    let large = prepare(&source(12, "", "flag")).unwrap();
    let automatic = choose(&large, &opts);
    assert_eq!(automatic.solver.selected, SolverEngine::Owned);
    assert_eq!(
        automatic.solver.reason,
        SolverSelectionReason::SupportedStructuralQuery
    );
    assert_eq!(automatic.verdict(), SolverVerdict::Query(Outcome::Holds));
    assert!(automatic.instance().is_some());
    let SolverEvidence::VerifiedOwned(result) = automatic.evidence else {
        panic!("automatic negative answer requires checked evidence");
    };
    assert_eq!(
        result.evidence.contradiction.unwrap().phase,
        StructuralProofPhase::Target
    );
    assert!(result.evidence.proof_verification.is_some());

    let tight = CheckOptions {
        work_limit: Some(0),
        ..opts
    };
    let cutoff = choose(&large, &tight);
    assert_eq!(cutoff.solver.selected, SolverEngine::Owned);
    assert_eq!(cutoff.verdict(), SolverVerdict::Query(Outcome::Cutoff));
    assert!(cutoff.instance().is_none());
    let SolverEvidence::VerifiedOwned(result) = cutoff.evidence else {
        panic!("automatic checking must keep the selected engine on cutoff");
    };
    assert_eq!(
        result.evidence.cutoff,
        Some(VerifiedStructuralCutoff::Search(
            StructuralProofPhase::Target
        ))
    );
    assert_eq!(result.evidence.work_used(), 0);

    let opts = CheckOptions {
        generation: GenerationMode::Generic,
        ..tight
    };
    let explicit_generator = choose(&large, &opts);
    assert_eq!(
        explicit_generator.solver.reason,
        SolverSelectionReason::ExistingCheckOptions
    );
    assert_eq!(explicit_generator.solver.selected, SolverEngine::Exhaustive);
}

#[test]
fn auto_distinguishes_a_violation_from_inconsistent_facts() {
    let check = |text: &str| {
        check_with_solver(
            &prepare(text).unwrap(),
            "S",
            "Safe",
            &CheckOptions::default(),
            Some(SolverMode::Auto),
        )
        .unwrap()
    };
    let text = source(12, "", "not flag");
    let violation = check(&text);
    assert_eq!(violation.solver.selected, SolverEngine::Owned);
    assert_eq!(
        violation.verdict(),
        SolverVerdict::Query(Outcome::Violation)
    );
    assert!(violation.instance().is_some());

    let contradictory =
        |free| source(free, "", "not flag").replace("fact Legal = flag", "fact Legal = false");
    let small = check(&contradictory(11));
    assert_eq!(small.solver.reason, SolverSelectionReason::SmallSearchSpace);
    assert_eq!(small.verdict(), SolverVerdict::NoAdmissibleConfiguration);
    assert!(small.instance().is_none());
    assert!(matches!(
        small.evidence,
        SolverEvidence::ExhaustiveNoInstance(_)
    ));

    let inconsistent = check(&contradictory(12));
    assert_eq!(inconsistent.solver.selected, SolverEngine::Owned);
    assert_eq!(
        inconsistent.verdict(),
        SolverVerdict::NoAdmissibleConfiguration
    );
    assert!(inconsistent.instance().is_none());
    let SolverEvidence::VerifiedOwned(result) = inconsistent.evidence else {
        panic!("inconsistent facts require checked evidence");
    };
    assert_eq!(
        result.evidence.contradiction.unwrap().phase,
        StructuralProofPhase::Facts
    );
}

#[test]
fn auto_falls_back_for_finite_set_cardinality() {
    let document = prepare(&source(
        12,
        "const votes: Set<Bool>",
        "cardinality(votes) < 3",
    ))
    .unwrap();
    let checked = check_with_solver(
        &document,
        "S",
        "Safe",
        &CheckOptions::default(),
        Some(SolverMode::Auto),
    )
    .unwrap();
    assert_eq!(checked.solver.selected, SolverEngine::Exhaustive);
    assert_eq!(
        checked.solver.reason,
        SolverSelectionReason::UnsupportedExpression
    );
    assert_eq!(checked.verdict(), SolverVerdict::Query(Outcome::Holds));
}

#[test]
fn auto_fallback_preserves_ordinary_partial_expression_errors() {
    let options = CheckOptions::default();
    let run = |doc: &model_workbench::Document| {
        check_with_solver(doc, "S", "Safe", &options, Some(SolverMode::Auto))
    };
    let extra = "const q: Seq<Bool, 1>";
    let unreachable = prepare(&source(12, extra, "true or head(q)")).unwrap();
    let checked = run(&unreachable).unwrap();
    assert_eq!(checked.solver.selected, SolverEngine::Exhaustive);
    assert_eq!(
        checked.solver.reason,
        SolverSelectionReason::UnsupportedExpression
    );
    assert_eq!(checked.verdict(), SolverVerdict::Query(Outcome::Holds));

    let reachable = prepare(&source(12, extra, "false or head(q)")).unwrap();
    let ordinary = check_with_options(&reachable, "S", "Safe", &options).unwrap_err();
    assert_eq!(ordinary.kind, DiagnosticKind::Evaluation);
    assert!(ordinary.message.contains("EmptyHead"));
    assert_eq!(run(&reachable).unwrap_err(), ordinary);
}

#[test]
fn a_compilation_budget_cutoff_falls_back_before_search() {
    let text = source(
        12,
        "sig A sig B",
        "all a in A: all b in B: a == a and b == b",
    )
    .replace(
        "scenario S {}",
        "scenario S { scope A = exactly 512 scope B = exactly 512 }",
    );
    let document = prepare(&text).unwrap();
    assert_eq!(
        model_workbench::satisfiability::compile(&document, "S", "Safe")
            .err()
            .expect("compilation should exceed its candidate limit")
            .kind,
        DiagnosticKind::Cutoff,
    );
    let options = CheckOptions {
        work_limit: Some(0),
        ..CheckOptions::default()
    };
    let report =
        check_with_solver(&document, "S", "Safe", &options, Some(SolverMode::Auto)).unwrap();
    assert_eq!(report.solver.selected, SolverEngine::Exhaustive);
    assert_eq!(
        report.solver.reason,
        SolverSelectionReason::CompilationBounds
    );
    assert_eq!(report.verdict(), SolverVerdict::Query(Outcome::Cutoff));
}

#[test]
fn auto_keeps_behavioral_and_temporal_queries_on_the_existing_checker() {
    let document = prepare(
        "model Progress {
            var done: Bool
            init { done == false }
            action finish() when not done { done := true }
            invariant Safe = done or not done
            temporal Finishes = always((not done) implies eventually(done))
            scenario S { assume weak_fair(finish()) }
            check Safe in S expect holds
            check Finishes in S expect holds
        }",
    )
    .unwrap();
    for (property, reason) in [
        ("Safe", SolverSelectionReason::BehavioralQuery),
        ("Finishes", SolverSelectionReason::TemporalQuery),
    ] {
        let report = check_with_solver(
            &document,
            "S",
            property,
            &CheckOptions::default(),
            Some(SolverMode::Auto),
        )
        .unwrap();
        assert_eq!(report.solver.selected, SolverEngine::Exhaustive);
        assert_eq!(report.solver.reason, reason);
        assert_eq!(report.verdict(), SolverVerdict::Query(Outcome::Holds));
    }
}
