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
