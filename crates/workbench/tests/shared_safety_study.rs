#![cfg(feature = "shared-safety-study")]

use model_workbench::{DiagnosticKind, Outcome, check, prepare, study_fixed_safety};

const SOURCE: &str = r"
model Study {
    const enabled: Bool
    var ready: Bool
    var queue: Seq<Bool, 1>
    init { not ready and queue == [] }
    action set() when enabled { ready := true }
    action invariant OnlyChanges = ready != ready'
    action invariant BadExpression = head(queue')
    invariant NeverReady = not ready
    invariant AlwaysBoolean = ready or not ready
    temporal EventuallyReady = always(true implies eventually(ready))
    scenario S { bind enabled = true }
    scenario Unbound {}
    check OnlyChanges in S
    check BadExpression in S
    check NeverReady in S
    check AlwaysBoolean in S
    check EventuallyReady in S
    check NeverReady in Unbound
}
";

#[test]
fn fixed_arms_keep_declared_witnesses_diagnostics_and_mixed_limits() {
    let document = prepare(SOURCE).unwrap();
    let requests = [
        ("OnlyChanges", 5000),
        ("NeverReady", 0),
        ("Missing", 5000),
        ("AlwaysBoolean", 5000),
        ("EventuallyReady", 5000),
        ("BadExpression", 5000),
        ("NeverReady", 5000),
    ];
    let isolated = study_fixed_safety(&document, "S", &requests, false).unwrap();
    let shared = study_fixed_safety(&document, "S", &requests, true).unwrap();
    assert!(isolated.traversal.is_none());
    assert!(shared.traversal.is_some());
    assert_eq!(shared.rows.len(), requests.len());
    for (row, steps) in [(0, 2), (6, 1)] {
        let check = shared.rows[row].as_ref().unwrap();
        assert_eq!(check.outcome, Ok(Outcome::Violation));
        assert_eq!(check.witness.as_ref().unwrap().steps.len(), steps);
    }
    assert_eq!(
        shared.rows[2].as_ref().unwrap_err().kind,
        DiagnosticKind::Input
    );

    for ((name, _), (actual, expected)) in
        requests.iter().zip(shared.rows.iter().zip(isolated.rows))
    {
        match (actual, expected) {
            (Err(actual), Err(expected)) => assert_eq!(actual, &expected, "{name}"),
            (Ok(actual), Ok(expected)) => {
                assert_eq!(actual.outcome, expected.outcome, "{name}");
                assert_eq!(actual.stats, expected.stats, "{name}");
                assert_eq!(actual.witness, expected.witness, "{name}");
                if actual.outcome == Ok(Outcome::Violation) {
                    let ordinary = check(&document, "S", name, None).unwrap();
                    assert_eq!(ordinary.outcome, Outcome::Violation);
                    assert_eq!(actual.witness, ordinary.witness);
                    model_workbench::replay(
                        &document,
                        &model_workbench::encode_trace(&ordinary).unwrap(),
                        None,
                    )
                    .unwrap();
                }
            }
            _ => panic!("the study arms disagreed for {name}"),
        }
    }
    assert_eq!(
        shared.rows[1].as_ref().unwrap().outcome,
        Ok(Outcome::Cutoff)
    );
    assert_eq!(shared.rows[3].as_ref().unwrap().outcome, Ok(Outcome::Holds));
    assert_eq!(
        shared.rows[4].as_ref().unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
    let error = shared.rows[5]
        .as_ref()
        .unwrap()
        .outcome
        .as_ref()
        .unwrap_err();
    let ordinary = check(&document, "S", "BadExpression", None).unwrap_err();
    assert_eq!(error.kind, ordinary.kind);
    assert_eq!(error.span, ordinary.span);
    assert!(error.span.is_some());
    let unbound = study_fixed_safety(&document, "Unbound", &[("NeverReady", 5000)], true).unwrap();
    assert!(unbound.traversal.is_none());
    assert_eq!(
        unbound.rows[0].as_ref().unwrap_err().kind,
        DiagnosticKind::Unsupported
    );
}

#[test]
fn ordinary_fixed_groups_are_eligible_only_under_compatible_batch_policy() {
    use model_workbench::{
        CheckOptions, GenerationMode, SolverMode, check_with_verified_solver, describe,
        try_shared_verified_safety,
    };

    let document = prepare(SOURCE).unwrap();
    let description = describe(&document).unwrap();
    let queries = [&description.queries[0], &description.queries[3]];
    let unbound = &description.queries[5];
    for limit in [0, 16, 42, 10_000] {
        let options = CheckOptions {
            work_limit: Some(limit),
            ..CheckOptions::default()
        };
        let actual = try_shared_verified_safety(&document, &queries, &options, None).unwrap();
        for (query, checked) in queries.iter().zip(actual) {
            let ordinary = check_with_verified_solver(
                &document,
                &query.scenario,
                &query.property,
                &options,
                None,
            )
            .unwrap();
            let checked = checked.unwrap();
            assert_eq!(checked.verdict(), ordinary.verdict());
            assert_eq!(checked.solver, ordinary.solver);
            let model_workbench::SolverEvidence::Exhaustive(ordinary) = ordinary.evidence else {
                panic!("expected exhaustive report");
            };
            let model_workbench::SolverEvidence::Exhaustive(checked) = checked.evidence else {
                panic!("expected shared exhaustive report");
            };
            assert_eq!(checked.stats, ordinary.stats);
            assert_eq!(checked.witness, ordinary.witness);
        }
    }
    let options = CheckOptions::default();
    assert!(
        try_shared_verified_safety(&document, &[queries[0], unbound], &options, None).is_none()
    );
    assert!(try_shared_verified_safety(&document, &[unbound, unbound], &options, None).is_none());
    assert!(
        try_shared_verified_safety(&document, &queries, &options, Some(SolverMode::Owned))
            .is_none()
    );
    let projected = CheckOptions {
        generation: GenerationMode::Projected,
        ..options
    };
    assert!(try_shared_verified_safety(&document, &queries, &projected, None).is_none());
}
