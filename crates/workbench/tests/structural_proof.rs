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
