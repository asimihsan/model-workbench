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
