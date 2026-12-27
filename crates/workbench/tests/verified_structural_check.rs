#![cfg(feature = "owned-structural-solver")]

use model_workbench::{
    DiagnosticKind, Outcome, check_instance, prepare,
    satisfiability::{
        OwnedStructuralAnswer as Answer, StructuralProofPhase as Phase, VerifiedStructuralCutoff,
        check_owned_verified, compile,
    },
};

fn model(fact: &str) -> String {
    format!(
        "model Publishing {{
            const ready: Bool
            fact Legal = {fact}
            invariant Valid = ready
            predicate Missing = not ready
            scenario Production {{}}
            scenario Other {{}}
            check Valid in Production
            check Valid in Other
            find instance Missing in Production
        }}"
    )
}

#[test]
fn verified_absence_has_a_checked_proof_and_a_typed_legal_configuration() {
    let document = prepare(&model("ready")).unwrap();
    for (property, expected) in [("Valid", Answer::Holds), ("Missing", Answer::NoMatch)] {
        let check = |work, retain_proof| {
            check_owned_verified(&document, "Production", property, work, retain_proof).unwrap()
        };
        let report = check(1_000_000, false);
        assert_eq!(report.answer, expected);
        let proof = report.contradiction.as_ref().unwrap();
        assert_eq!(proof.phase, Phase::Target);
        assert!(proof.artifact.is_none());
        assert!(report.instance.is_some());
        assert!(report.target.is_some() && report.facts.is_some());
        assert!(report.verification.is_some() && report.proof_verification.is_some());

        let target_work = report.target.unwrap().used;
        let facts_work = report.facts.unwrap().used;
        assert!(facts_work > 0);
        for budget in [target_work, target_work + facts_work - 1] {
            let prefix = check(budget, true);
            assert_eq!(prefix.answer, Answer::Cutoff);
            assert_eq!(
                prefix.cutoff,
                Some(VerifiedStructuralCutoff::Search(Phase::Facts))
            );
            assert_eq!(prefix.target.unwrap().used, target_work);
            assert!(prefix.work_used() <= budget);
            assert!(prefix.verification.is_none() && prefix.proof_verification.is_none());
            assert!(prefix.contradiction.is_none() && prefix.instance.is_none());
        }

        let completed = check(report.work_used(), true);
        assert_eq!(completed.answer, expected);
        assert_eq!(completed.work_used(), report.work_used());
        let bytes = completed.contradiction.unwrap().artifact.unwrap();
        let formula = compile(&document, "Production", property).unwrap();
        let replay = formula
            .replay_proof(&bytes, Phase::Target, 1_000_000)
            .unwrap();
        assert_eq!(replay.used, completed.proof_verification.unwrap().used);
        let wrong = compile(&document, "Other", "Valid").unwrap();
        assert_eq!(
            wrong
                .replay_proof(&bytes, Phase::Target, 1_000_000)
                .unwrap_err()
                .kind,
            DiagnosticKind::Input,
        );
        assert_eq!(
            formula
                .replay_proof(&bytes, Phase::Facts, 1_000_000)
                .unwrap_err()
                .kind,
            DiagnosticKind::Input,
        );

        let limit = report.work_used() - 1;
        let cutoff = check(limit, true);
        assert_eq!(cutoff.answer, Answer::Cutoff);
        assert_eq!(
            cutoff.cutoff,
            Some(VerifiedStructuralCutoff::ProofChecking(Phase::Target))
        );
        assert!(cutoff.contradiction.is_none() && cutoff.instance.is_none());
        assert!(cutoff.work_used() <= limit);
    }
}

#[test]
fn inconsistent_facts_prove_the_facts_phase_without_an_instance() {
    let document = prepare(&model("false")).unwrap();
    let report = check_owned_verified(&document, "Production", "Valid", 1_000_000, true).unwrap();
    assert_eq!(report.answer, Answer::NoAdmissibleConfiguration);
    assert!(report.instance.is_none() && report.verification.is_none());
    let contradiction = report.contradiction.as_ref().unwrap();
    assert_eq!(contradiction.phase, Phase::Facts);
    let formula = compile(&document, "Production", "Valid").unwrap();
    let proof = contradiction.artifact.as_deref().unwrap();
    assert!(formula.replay_proof(proof, Phase::Facts, 1_000_000).is_ok());
    let cutoff = check_owned_verified(
        &document,
        "Production",
        "Valid",
        report.work_used() - 1,
        false,
    )
    .unwrap();
    assert_eq!(cutoff.answer, Answer::Cutoff);
    assert_eq!(
        cutoff.cutoff,
        Some(VerifiedStructuralCutoff::ProofChecking(Phase::Facts))
    );
}

#[test]
fn one_pass_facts_proof_retains_required_learned_clauses() {
    let document = prepare(
        "model Publishing {
            const a: Bool const b: Bool
            fact First = a or b
            fact Second = a or not b
            fact Third = not a or b
            fact Fourth = not a or not b
            invariant Valid = true
            scenario S {}
            check Valid in S
        }",
    )
    .unwrap();
    let report = check_owned_verified(&document, "S", "Valid", 100_000, true).unwrap();
    assert_eq!(report.answer, Answer::NoAdmissibleConfiguration);
    let proof = report.contradiction.unwrap().artifact.unwrap();
    let formula = compile(&document, "S", "Valid").unwrap();
    assert!(
        formula
            .decode_proof(&proof, Phase::Facts)
            .unwrap()
            .clauses
            .len()
            > 1
    );
    let replay = formula.replay_proof(&proof, Phase::Facts, 100_000).unwrap();
    assert_eq!(replay.used, report.proof_verification.unwrap().used);
}

#[test]
fn verified_counterexample_runs_no_facts_search_or_proof_checker() {
    let document = prepare(&model("true")).unwrap();
    let report = check_owned_verified(&document, "Production", "Valid", 1_000_000, true).unwrap();
    assert!(matches!(report.answer, Answer::Violation { .. }));
    assert!(report.facts.is_none() && report.contradiction.is_none());
    assert!(report.proof_verification.is_none());
    let instance = report.instance.as_ref().unwrap();
    assert_eq!(
        check_instance(&document, "Production", "Valid", instance, None)
            .unwrap()
            .outcome,
        Outcome::Violation,
    );
    let cutoff = check_owned_verified(
        &document,
        "Production",
        "Valid",
        report.work_used() - 1,
        false,
    )
    .unwrap();
    assert_eq!(cutoff.answer, Answer::Cutoff);
    assert_eq!(
        cutoff.cutoff,
        Some(VerifiedStructuralCutoff::TypedVerification)
    );
    assert!(cutoff.instance.is_none());
    let zero = check_owned_verified(&document, "Production", "Valid", 0, false).unwrap();
    assert_eq!(
        zero.cutoff,
        Some(VerifiedStructuralCutoff::Search(Phase::Target))
    );
    assert_eq!(zero.work_used(), 0);
}
