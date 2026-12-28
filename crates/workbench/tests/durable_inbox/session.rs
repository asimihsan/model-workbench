use super::{
    INITIAL, MODEL, REQUESTS, atom, binding, decode, oracle, prepare, successors, violated,
};
use model_workbench::{DiagnosticKind, SessionError, SessionModel, Step, Value};
use proptest::prelude::*;
use std::collections::BTreeSet;

const LIMIT: u64 = 5_000_000;

#[test]
fn session_edges_match_the_inbox_oracle_and_original_predicates() {
    let document = prepare(MODEL).unwrap();
    for (policy, scenario) in ["Safe", "Split", "Forgotten", "LostEffect"]
        .into_iter()
        .enumerate()
    {
        let model = SessionModel::prepare_with_predicates(
            &document,
            scenario,
            "Defined",
            &["CrashBeforeAck", "AckedEffect"],
        )
        .unwrap();
        assert_eq!(model.source_sha256(), document.source_sha256());
        assert_eq!(model.scenario(), scenario);
        assert_eq!(model.property(), "Defined");
        let instance = model.bind(None, LIMIT).unwrap();
        let mut session = instance.open(LIMIT).unwrap();
        session.select_unique_initial().unwrap();
        let mut pending = vec![(INITIAL, Vec::<Step>::new())];
        let mut seen = BTreeSet::new();
        let mut count = 0;
        while let Some((state, prefix)) = pending.pop() {
            if !seen.insert(state) {
                continue;
            }
            session.reset().unwrap();
            for step in &prefix {
                session
                    .apply_to(&step.action, &step.arguments, &step.destination)
                    .unwrap();
            }
            assert_eq!(decode(&session.state().unwrap()), state);
            assert_eq!(
                session.evaluate_named("CrashBeforeAck").unwrap(),
                !state.up && state.inbox != 0 && state.acknowledged == 0
            );
            assert_eq!(
                session.evaluate_named("AckedEffect").unwrap(),
                state.acknowledged & !state.effects == 0
            );
            let expected = successors(&state, policy)
                .into_iter()
                .map(|edge| (edge.action.to_owned(), edge.arguments, edge.target))
                .collect::<BTreeSet<_>>();
            let edges = session.enabled_edges().unwrap();
            let actual = edges
                .iter()
                .map(|edge| {
                    let arguments = edge
                        .arguments
                        .iter()
                        .map(|arg| oracle::ordinal(&arg.value, REQUESTS))
                        .collect::<Vec<_>>();
                    (edge.action.clone(), arguments, decode(&edge.destination))
                })
                .collect::<BTreeSet<_>>();
            assert_eq!(actual, expected);
            assert_eq!(edges.len(), expected.len());
            count += edges.len() as u64;
            for edge in edges {
                session
                    .apply_to(&edge.action, &edge.arguments, &edge.destination)
                    .unwrap();
                assert_eq!(session.state().unwrap(), edge.destination);
                session.reset().unwrap();
                for step in &prefix {
                    session
                        .apply_to(&step.action, &step.arguments, &step.destination)
                        .unwrap();
                }
                let state = decode(&edge.destination);
                if !seen.contains(&state) {
                    let mut path = prefix.clone();
                    path.push(edge);
                    pending.push((state, path));
                }
            }
        }
        let report = super::check(&document, scenario, "Defined", None).unwrap();
        assert_eq!(report.outcome, super::Outcome::Holds);
        assert_eq!(
            (seen.len() as u64, count),
            (report.stats.states, report.stats.named_edges)
        );
    }
}

proptest! {
    #[test]
    fn bounded_commands_agree_with_the_independent_inbox_machine(
        policy in 0usize..4,
        commands in prop::collection::vec((0usize..8, 0usize..2), 0..32)
    ) {
        let document = prepare(MODEL).unwrap();
        let scenario = ["Safe", "Split", "Forgotten", "LostEffect"][policy];
        let property = if policy == 3 { "AckedEffect" } else { "AtMostOnce" };
        let model = SessionModel::prepare(&document, scenario, property).unwrap();
        let instance = model.bind(None, LIMIT).unwrap();
        let mut session = instance.open(LIMIT).unwrap();
        session.select_unique_initial().unwrap();
        let mut state = INITIAL;
        for (operation, request) in commands {
            let action = ["submit", "commit", "apply", "recordMarker", "duplicate", "ack", "crash", "recover"][operation];
            let requested = (operation < 6).then_some(request as u8);
            let values = requested.map(|_| binding("r", atom("Request", REQUESTS[request])));
            let expected = successors(&state, policy).into_iter().find(|edge|
                edge.action == action && edge.arguments.iter().copied().eq(requested)
            );
            let work_before = session.work();
            let result = session.apply(action, values.as_slice());
            prop_assert!(session.work() > work_before);
            if let Some(edge) = expected {
                prop_assert_eq!(result, Ok(()));
                state = edge.target;
            } else {
                prop_assert_eq!(result, Err(SessionError::Disabled));
            }
            prop_assert_eq!(decode(&session.state().unwrap()), state);
            prop_assert_eq!(session.evaluate().unwrap(), !violated(&state, property));
        }
        session.reset().unwrap();
        prop_assert_eq!(decode(&session.state().unwrap()), INITIAL);
    }
}

const CHOICE: &str = r#"
model Choice {
  var x: Bool
  init { x == false }
  action choose() where { true }
  action idle() when true { x := x }
  action change(value: Bool) when true { x := value }
  invariant Valid = true
  scenario S {}
  check Valid in S
}
"#;

#[test]
fn ambiguity_requires_both_destinations_and_failed_steps_preserve_state() {
    let document = prepare(CHOICE).unwrap();
    let model = SessionModel::prepare(&document, "S", "Valid").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut full = instance.open(LIMIT).unwrap();
    full.select_unique_initial().unwrap();
    let start = full.state().unwrap();
    assert_eq!(
        full.apply("choose", &[]),
        Err(SessionError::AmbiguousDestination)
    );
    let boundary = full.work();
    for limit in [boundary - 1, boundary, boundary + 1] {
        let mut session = instance.open(limit).unwrap();
        session.select_unique_initial().unwrap();
        let error = session.apply("choose", &[]).unwrap_err();
        if limit < boundary {
            assert!(
                matches!(error, SessionError::Diagnostic(error) if error.kind == DiagnosticKind::Cutoff)
            );
            assert_eq!(session.work(), limit);
        } else {
            assert_eq!(error, SessionError::AmbiguousDestination);
            assert_eq!(session.work(), boundary);
        }
        assert_eq!(session.state().unwrap(), start);
    }
    let choices = full.enabled_edges().unwrap();
    assert!(
        choices
            .iter()
            .any(|edge| edge.action == "idle" && edge.destination == start)
    );
    let choice = choices
        .iter()
        .find(|edge| edge.action == "choose" && edge.destination != start)
        .unwrap();
    full.apply_to(&choice.action, &choice.arguments, &choice.destination)
        .unwrap();
    assert_eq!(full.state().unwrap(), choice.destination);
    assert_eq!(
        full.apply_to("idle", &[], &start),
        Err(SessionError::InvalidDestination)
    );
    assert_eq!(full.state().unwrap(), choice.destination);
    let invalid = [binding("value", Value::Nat(0))];
    assert!(matches!(
        full.apply("change", &invalid),
        Err(SessionError::InvalidCall(_))
    ));
    assert!(matches!(
        full.apply("unknown", &[]),
        Err(SessionError::InvalidCall(_))
    ));
    assert_eq!(full.state().unwrap(), choice.destination);
}

#[test]
fn a_later_evaluation_error_prevents_applying_an_earlier_destination() {
    let source = CHOICE
        .replace("var x: Bool", "var x: Bool\n  var q: Seq<Bool, 1>")
        .replace("x == false", "x == false and q == []")
        .replace(
            "where { true }",
            "where { q' == q and (not x' or head(q)) }",
        );
    let document = prepare(&source).unwrap();
    let model = SessionModel::prepare(&document, "S", "Valid").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut session = instance.open(LIMIT).unwrap();
    session.select_unique_initial().unwrap();
    let last = session.state().unwrap();
    assert!(matches!(
        session.apply("choose", &[]),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Evaluation
            && error.message.contains("EmptyHead")
    ));
    assert_eq!(session.state().unwrap(), last);
    session.apply("idle", &[]).unwrap();
    assert_eq!(session.state().unwrap(), last);
}

#[test]
fn ambiguous_initialization_requires_an_explicit_selection() {
    let document = prepare(&CHOICE.replace("init { x == false }", "init { true }")).unwrap();
    let model = SessionModel::prepare(&document, "S", "Valid").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut session = instance.open(LIMIT).unwrap();
    assert_eq!(
        session.select_unique_initial(),
        Err(SessionError::AmbiguousInitialState)
    );
    assert_eq!(session.state(), Err(SessionError::InitialNotSelected));
    let possible = session.initial_states().unwrap();
    assert_eq!(possible.len(), 2);
    session.select_initial(&possible[1]).unwrap();
    session.apply_to("choose", &[], &possible[0]).unwrap();
    assert_eq!(session.state().unwrap(), possible[0]);
    session.reset().unwrap();
    assert_eq!(session.state().unwrap(), possible[1]);
}

#[test]
fn pin_validation_distinguishes_invalid_bindings_from_false_facts() {
    use model_workbench::Instance;

    let source = CHOICE
        .replace(
            "var x: Bool",
            "const allowed: Bool\n  var x: Bool\n  fact Permission = allowed",
        )
        .replace(
            "scenario S {}",
            "scenario S {}\n  scenario Fixed { bind allowed = true }",
        )
        .replace(
            "check Valid in S",
            "check Valid in S\n  check Valid in Fixed",
        );
    let document = prepare(&source).unwrap();
    let unbound = SessionModel::prepare(&document, "S", "Valid").unwrap();
    assert!(matches!(unbound.bind(None, LIMIT), Err(error) if error.kind == DiagnosticKind::Input));
    let denied = Instance {
        scope: Default::default(),
        bindings: vec![binding("allowed", Value::Bool(false))],
    };
    let pin = unbound.bind(Some(&denied), LIMIT).unwrap();
    assert!(matches!(pin.open(LIMIT), Err(error) if error.kind == DiagnosticKind::NoInstance));

    let fixed = SessionModel::prepare(&document, "Fixed", "Valid").unwrap();
    let pin = fixed.bind(Some(&denied), LIMIT).unwrap();
    assert!(matches!(pin.open(LIMIT), Err(error) if error.kind == DiagnosticKind::Input));
    let pin = fixed.bind(None, LIMIT).unwrap();
    assert!(pin.open(LIMIT).is_ok());
}

#[test]
fn an_oversized_initial_list_is_a_cutoff_without_selecting_a_state() {
    let vars = (0..13)
        .map(|id| format!("var v{id}: Bool"))
        .collect::<Vec<_>>()
        .join("\n");
    let source = format!(
        "model Many {{\n{vars}\ninit {{ true }}\ninvariant Valid = true\nscenario S {{}}\ncheck Valid in S\n}}"
    );
    let document = prepare(&source).unwrap();
    let model = SessionModel::prepare(&document, "S", "Valid").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut session = instance.open(LIMIT).unwrap();
    assert_eq!(
        session.select_unique_initial(),
        Err(SessionError::AmbiguousInitialState)
    );
    assert!(
        matches!(session.initial_states(), Err(SessionError::Diagnostic(error))
        if error.kind == DiagnosticKind::Cutoff && error.message.contains("MaterializationLimit"))
    );
    assert_eq!(session.state(), Err(SessionError::InitialNotSelected));
}

#[test]
fn explicit_destination_never_commits_on_a_cutoff() {
    let document = prepare(CHOICE).unwrap();
    let model = SessionModel::prepare(&document, "S", "Valid").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut full = instance.open(LIMIT).unwrap();
    full.select_unique_initial().unwrap();
    let start = full.state().unwrap();
    let setup_work = full.work();
    let target = vec![binding("x", Value::Bool(true))];
    full.apply_to("choose", &[], &target).unwrap();
    let completed = full.work();
    assert!(setup_work < completed);
    for limit in setup_work..=completed {
        let mut session = instance.open(limit).unwrap();
        session.select_unique_initial().unwrap();
        let result = session.apply_to("choose", &[], &target);
        if limit < completed {
            assert!(
                matches!(result, Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff)
            );
            assert_eq!(session.state().unwrap(), start);
        } else {
            assert_eq!(result, Ok(()));
            assert_eq!(session.state().unwrap(), target);
        }
        assert_eq!(session.work(), limit);
    }
}
