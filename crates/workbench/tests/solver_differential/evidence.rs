//! Bind automatically selected evidence to the question and supplied configuration.

use std::fmt::Write as _;

use model_workbench::{
    Binding, CheckOptions, DiagnosticKind, GenerationEngine, GenerationMode, Instance, Outcome,
    SolverEngine, SolverEvidence, SolverMode, SolverSelectionReason, SolverVerdict, Value,
    check_pinned_with_solver, check_with_retained_proof, prepare,
    satisfiability::{StructuralProofPhase, compile},
};
use proptest::prelude::*;

const AXES: usize = 13;
const WORK: u64 = 1_000_000;

fn source(fact: &str) -> String {
    let mut axes = String::new();
    for axis in 0..AXES {
        writeln!(axes, "const axis{axis}: Bool").unwrap();
    }
    format!(
        "model Deployment {{
            const ready: Bool
            {axes}
            fact Legal = {fact}
            invariant Safe = ready
            invariant Equivalent = ready
            scenario Production {{}}
            scenario Staging {{}}
            check Safe in Production
            check Equivalent in Production
            check Safe in Staging
        }}"
    )
}

fn options() -> CheckOptions {
    CheckOptions {
        work_limit: Some(WORK),
        ..Default::default()
    }
}

#[test]
fn automatic_proof_replay_requires_the_original_source_query_and_phase() {
    use StructuralProofPhase::{Facts, Target};
    for (fact, phase, wrong_phase, expected) in [
        ("ready", Target, Facts, SolverVerdict::Query(Outcome::Holds)),
        (
            "ready and not ready",
            Facts,
            Target,
            SolverVerdict::NoAdmissibleConfiguration,
        ),
    ] {
        let source = source(fact);
        let document = prepare(&source).unwrap();
        let different_source = prepare(&format!("{source}\n")).unwrap();
        let report = check_with_retained_proof(
            &document,
            "Production",
            "Safe",
            &options(),
            Some(SolverMode::Auto),
        )
        .unwrap();
        assert_eq!(report.solver.selected, SolverEngine::Owned);
        assert_eq!(report.verdict(), expected);
        let SolverEvidence::VerifiedOwned(report) = report.evidence else {
            panic!("automatic structural SAT must return independently verified evidence");
        };
        let contradiction = report.evidence.contradiction.unwrap();
        assert_eq!(contradiction.phase, phase);
        let artifact = contradiction.artifact.unwrap();
        let original = compile(&document, "Production", "Safe").unwrap();
        assert_eq!(
            original.replay_proof(&artifact, phase, WORK).unwrap().used,
            report.evidence.proof_verification.unwrap().used,
        );

        // The substituted selections express the same Boolean question.
        // A proof still belongs to just one source, scenario, property, and phase.
        for (document, scenario, property, requested_phase) in [
            (&document, "Production", "Safe", wrong_phase),
            (&document, "Production", "Equivalent", phase),
            (&document, "Staging", "Safe", phase),
            (&different_source, "Production", "Safe", phase),
        ] {
            let formula = compile(document, scenario, property).unwrap();
            let error = formula
                .replay_proof(&artifact, requested_phase, WORK)
                .unwrap_err();
            assert_eq!(error.kind, DiagnosticKind::Input);
        }
    }
}

#[test]
fn auto_honors_explicit_generation_even_on_a_wide_supported_query() {
    let document = prepare(&source("true")).unwrap();
    let check = |options: &CheckOptions| {
        check_with_retained_proof(
            &document,
            "Production",
            "Safe",
            options,
            Some(SolverMode::Auto),
        )
    };
    let choice = check(&options()).unwrap();
    assert_eq!(choice.solver.selected, SolverEngine::Owned);
    let custom = check(&CheckOptions {
        generation: GenerationMode::Generic,
        ..options()
    })
    .unwrap();
    assert_eq!(custom.solver.selected, SolverEngine::Exhaustive);
    assert_eq!(
        custom.solver.reason,
        SolverSelectionReason::ExistingCheckOptions
    );
    assert_eq!(custom.verdict(), SolverVerdict::Query(Outcome::Violation));
    assert_eq!(custom.verdict(), choice.verdict());
    let SolverEvidence::Exhaustive(checked) = custom.evidence else {
        panic!("explicit generation must use exhaustive evidence");
    };
    assert_eq!(checked.engine, GenerationEngine::Generic);
    let unsupported = check(&CheckOptions {
        generation: GenerationMode::Structured,
        ..options()
    })
    .unwrap_err();
    assert_eq!(unsupported.kind, DiagnosticKind::Unsupported);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn complete_pins_cannot_be_replaced_by_another_valid_configuration(
        ready in any::<bool>(),
        axes in any::<[bool; AXES]>(),
    ) {
        let document = prepare(&source("true")).unwrap();
        let mut bindings = vec![Binding { name: "ready".into(), value: Value::Bool(ready) }];
        bindings.extend(axes.into_iter().enumerate().map(|(axis, enabled)| Binding {
            name: format!("axis{axis}"),
            value: Value::Bool(enabled),
        }));
        let instance = Instance { scope: Default::default(), bindings };
        let pinned = |mode| {
            check_pinned_with_solver(&document, "Production", "Safe", &instance, &options(), Some(mode))
        };
        let expected = SolverVerdict::Query(if ready { Outcome::Holds } else { Outcome::Violation });
        for mode in [SolverMode::Auto, SolverMode::Exhaustive] {
            let report = pinned(mode).unwrap();
            prop_assert_eq!(report.solver.reason, SolverSelectionReason::PinnedConfiguration);
            prop_assert_eq!(report.solver.selected, SolverEngine::Exhaustive);
            prop_assert_eq!(report.verdict(), expected);
            let SolverEvidence::Exhaustive(checked) = &report.evidence else {
                panic!("a complete pin must use the typed evaluator");
            };
            prop_assert_eq!(checked.engine, GenerationEngine::Pinned);
            if let Some(actual) = report.instance() {
                prop_assert!(!ready);
                prop_assert_eq!(&actual.scope, &instance.scope);
                prop_assert_eq!(actual.bindings.len(), instance.bindings.len());
                for binding in &instance.bindings {
                    prop_assert!(actual.bindings.contains(binding));
                }
            } else {
                prop_assert!(ready);
            }
        }
        prop_assert_eq!(pinned(SolverMode::Owned).unwrap_err().kind, DiagnosticKind::Unsupported);
    }
}
