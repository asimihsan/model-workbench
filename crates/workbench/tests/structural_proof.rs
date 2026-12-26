use model_workbench::{
    DiagnosticKind, prepare,
    satisfiability::{StructuralProof, StructuralProofPhase, compile},
};

const SOURCE: &str = "model Publishing {
    const ready: Bool
    fact Legal = ready
    invariant Valid = ready
    scenario S {}
    scenario Pinned { bind ready = true }
    check Valid in S
    check Valid in Pinned
}";

#[test]
fn transport_binds_the_proof_to_the_source_selection_and_phase() {
    let document = prepare(SOURCE).unwrap();
    let formula = compile(&document, "S", "Valid").unwrap();
    let proof = StructuralProof {
        phase: StructuralProofPhase::Target,
        clauses: vec![vec![]],
    };
    let bytes = formula.encode_proof(&proof).unwrap();
    assert_eq!(formula.decode_proof(&bytes, proof.phase).unwrap(), proof);
    assert_eq!(
        formula
            .decode_proof(&bytes, StructuralProofPhase::Facts)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input
    );

    let pinned = compile(&document, "Pinned", "Valid").unwrap();
    assert_eq!(
        pinned.decode_proof(&bytes, proof.phase).unwrap_err().kind,
        DiagnosticKind::Input
    );
    let another_source = prepare(&format!("{SOURCE}\n")).unwrap();
    let another_formula = compile(&another_source, "S", "Valid").unwrap();
    assert_eq!(
        another_formula
            .decode_proof(&bytes, proof.phase)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input
    );
}

#[test]
fn transport_rejects_tampered_payloads_and_missing_contradiction() {
    let document = prepare(SOURCE).unwrap();
    let formula = compile(&document, "S", "Valid").unwrap();
    let mut proof = StructuralProof {
        phase: StructuralProofPhase::Target,
        clauses: vec![vec![2], vec![]],
    };
    let bytes = formula.encode_proof(&proof).unwrap();
    let mut envelope: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    envelope["payload"]["run"] = serde_json::Value::Null;
    assert!(
        formula
            .decode_proof(&serde_json::to_vec(&envelope).unwrap(), proof.phase)
            .is_err()
    );
    envelope["payload"].as_object_mut().unwrap().remove("run");
    envelope["payload"]["clauses"][0][0] = serde_json::json!(-2);
    let edited = serde_json::to_vec(&envelope).unwrap();
    let error = formula.decode_proof(&edited, proof.phase).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("digest"));

    proof.clauses.pop();
    assert_eq!(
        formula.encode_proof(&proof).unwrap_err().kind,
        DiagnosticKind::Input
    );
}

#[test]
fn transport_requires_object_records_and_checks_the_compiled_formula() {
    let document = prepare(SOURCE).unwrap();
    let mut formula = compile(&document, "S", "Valid").unwrap();
    let proof = StructuralProof {
        phase: StructuralProofPhase::Target,
        clauses: vec![vec![]],
    };
    let bytes = formula.encode_proof(&proof).unwrap();
    let mut envelope: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let positional =
        serde_json::json!([envelope["version"], envelope["sha256"], envelope["payload"]]);
    assert!(
        formula
            .decode_proof(&serde_json::to_vec(&positional).unwrap(), proof.phase)
            .is_err()
    );
    let payload = &envelope["payload"];
    envelope["payload"] = serde_json::json!([
        payload["checker"],
        payload["source_sha256"],
        payload["scenario"],
        payload["property"],
        payload["formula_sha256"],
        payload["phase"],
        payload["clauses"]
    ]);
    assert!(
        formula
            .decode_proof(&serde_json::to_vec(&envelope).unwrap(), proof.phase)
            .is_err()
    );

    formula.target = -formula.target;
    assert!(formula.decode_proof(&bytes, proof.phase).is_err());
    formula.target = -formula.target;
    formula.clauses.push(vec![formula.target]);
    assert!(formula.decode_proof(&bytes, proof.phase).is_err());
}

#[test]
fn proof_decoder_classifies_structural_limits_as_cutoffs() {
    let document = prepare(SOURCE).unwrap();
    let formula = compile(&document, "S", "Valid").unwrap();
    let proof = StructuralProof {
        phase: StructuralProofPhase::Target,
        clauses: vec![vec![]],
    };
    let base = formula.encode_proof(&proof).unwrap();
    let mut envelope: serde_json::Value = serde_json::from_slice(&base).unwrap();
    for clauses in [
        vec![vec![1; 513], vec![]],
        vec![Vec::new(); 65_537],
        vec![vec![1; 512]; 513],
    ] {
        envelope["payload"]["clauses"] = serde_json::json!(clauses);
        let bytes = serde_json::to_vec(&envelope).unwrap();
        assert_eq!(
            formula.decode_proof(&bytes, proof.phase).unwrap_err().kind,
            DiagnosticKind::Cutoff
        );
    }
    envelope["payload"]["clauses"] = serde_json::json!([[1.5], []]);
    let bytes = serde_json::to_vec(&envelope).unwrap();
    assert_eq!(
        formula.decode_proof(&bytes, proof.phase).unwrap_err().kind,
        DiagnosticKind::Input
    );
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn exact_proof_replay_distinguishes_target_unsat_from_admissibility() {
    use std::num::NonZeroU64;

    let document = prepare(SOURCE).unwrap();
    let formula = compile(&document, "S", "Valid").unwrap();
    let limit = NonZeroU64::new(10_000).unwrap();
    let checked = formula
        .certify_phase(StructuralProofPhase::Target, limit, 10_000)
        .unwrap()
        .unwrap();
    assert!(checked.search.used > 0);
    assert!(checked.checker.used > 0);
    let mut envelope: serde_json::Value = serde_json::from_slice(&checked.artifact).unwrap();
    let run = &envelope["payload"]["run"];
    assert!(
        run["solver_source"]
            .as_str()
            .unwrap()
            .contains("constraint-solver.git?rev=")
    );
    assert_eq!(run["search_work_limit"], "10000");
    assert_eq!(run["search_work_used"], checked.search.used.to_string());
    assert_eq!(run["checker_work_used"], checked.checker.used.to_string());
    let original_run = run.clone();
    envelope["payload"]["run"] = serde_json::json!([
        run["solver_source"],
        run["search_work_limit"],
        run["search_work_used"],
        run["checker_work_limit"],
        run["checker_work_used"]
    ]);
    assert!(
        formula
            .decode_proof(
                &serde_json::to_vec(&envelope).unwrap(),
                StructuralProofPhase::Target
            )
            .is_err()
    );
    envelope["payload"]["run"] = original_run;
    envelope["payload"]["run"]["solver_source"] = serde_json::json!("other-solver");
    let modified = serde_json::to_vec(&envelope).unwrap();
    let error = formula
        .replay_proof(&modified, StructuralProofPhase::Target, 10_000)
        .unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("solver source"));
    assert!(
        formula
            .certify_phase(StructuralProofPhase::Facts, limit, 10_000)
            .unwrap()
            .is_none()
    );
    let complete = formula
        .replay_proof(
            &checked.artifact,
            StructuralProofPhase::Target,
            checked.checker.used,
        )
        .unwrap();
    assert_eq!(complete.used, checked.checker.used);
    assert_eq!(
        formula
            .replay_proof(
                &checked.artifact,
                StructuralProofPhase::Target,
                complete.used - 1,
            )
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff,
    );
    assert_eq!(
        formula
            .certify_phase(StructuralProofPhase::Target, limit, 0)
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff,
    );
    assert_eq!(
        formula
            .replay_proof(&checked.artifact, StructuralProofPhase::Facts, 10_000)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input,
    );
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn facts_proof_checks_a_nonroot_contradiction_and_rejects_a_forged_transcript() {
    use std::num::NonZeroU64;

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
    let formula = compile(&document, "S", "Valid").unwrap();
    let limit = NonZeroU64::new(10_000).unwrap();
    let checked = formula
        .certify_phase(StructuralProofPhase::Facts, limit, 10_000)
        .unwrap()
        .unwrap();
    let proof = formula
        .decode_proof(&checked.artifact, StructuralProofPhase::Facts)
        .unwrap();
    assert!(
        proof.clauses.len() > 1,
        "fixture should require a learned clause"
    );
    let forged = formula
        .encode_proof(&StructuralProof {
            phase: StructuralProofPhase::Facts,
            clauses: vec![vec![]],
        })
        .unwrap();
    assert_eq!(
        formula
            .replay_proof(&forged, StructuralProofPhase::Facts, 10_000)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay,
    );
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn proof_for_a_pinned_singleton_payload_preserves_the_legal_binding() {
    use std::num::NonZeroU64;

    use model_workbench::satisfiability::{OwnedStructuralAnswer, check_owned};
    use model_workbench::{Outcome, check};

    let document = prepare(
        "model Publishing {
            enum Team { News }
            enum Operation { Stage }
            enum Grant { Granted(Team, Operation) }
            const grant: Grant
            invariant Valid = all t in Team: grant == Granted(t, Stage)
            scenario S { bind grant = Granted(News, Stage) }
            check Valid in S
        }",
    )
    .unwrap();

    let ordinary = check(&document, "S", "Valid", None).unwrap();
    assert_eq!(ordinary.outcome, Outcome::Holds);
    let (verdict, evidence) = check_owned(&document, "S", "Valid", 5000).unwrap();
    assert_eq!(verdict, OwnedStructuralAnswer::Holds);
    let witness = evidence.instance.unwrap();
    assert_eq!(witness.bindings, ordinary.selection.bindings);
    assert_eq!(witness.bindings.len(), 1);

    let formula = compile(&document, "S", "Valid").unwrap();
    let phase = StructuralProofPhase::Target;
    let checked = formula
        .certify_phase(phase, NonZeroU64::new(5000).unwrap(), 5000)
        .unwrap()
        .unwrap();
    let replay = formula
        .replay_proof(&checked.artifact, phase, 5000)
        .unwrap();
    assert_eq!(replay.used, checked.checker.used);
}
