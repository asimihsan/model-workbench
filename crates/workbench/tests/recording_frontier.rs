#![cfg(feature = "model-session-study")]

use model_workbench::{
    Binding, DiagnosticKind, FrontierCall, FrontierStatus, OperationObservation, STUTTER_ACTION,
    SessionError, SessionModel, State, Value, prepare, state_field,
};
use proptest::prelude::*;

#[path = "recording_frontier/planning.rs"]
mod planning;

const LIMIT: u64 = 5_000_000;
const MODEL: &str = r#"
model Replies {
  var hidden: Bool
  var ready: Bool
  init { not ready }
  action expose() when hidden { ready := true }
  action clear() when true { hidden := false ready := false }
  action choose() where { ready' == ready }
  action idle() when true { ready := ready }
  invariant Safe = not ready
  scenario S {}
  check Safe in S
}
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Point {
    hidden: bool,
    ready: bool,
}

fn point(state: &State) -> Point {
    let read = |name| match state_field(state, name) {
        Some(Value::Bool(value)) => *value,
        _ => panic!("missing Boolean field {name}"),
    };
    Point {
        hidden: read("hidden"),
        ready: read("ready"),
    }
}

#[test]
fn ambiguous_histories_can_converge_and_a_later_observation_selects_one() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut frontier = instance
        .observation_frontier(LIMIT, 16, |state| Ok(Some(point(state).hidden)))
        .unwrap();
    assert_eq!(
        frontier.status(),
        FrontierStatus::Compatible { step: 0, paths: 2 }
    );
    assert_eq!(
        frontier
            .advance(&[FrontierCall::named("clear", [])], |_, _, _, history| Ok(
                Some(*history)
            ))
            .unwrap(),
        FrontierStatus::Compatible { step: 1, paths: 2 }
    );
    let mut histories = frontier
        .histories()
        .map(|(state, original)| (point(state), *original))
        .collect::<Vec<_>>();
    histories.sort_unstable();
    assert_eq!(
        histories,
        vec![
            (
                Point {
                    hidden: false,
                    ready: false
                },
                false
            ),
            (
                Point {
                    hidden: false,
                    ready: false
                },
                true
            )
        ]
    );
    assert_eq!(
        frontier
            .advance(&[FrontierCall::Stutter], |_, _, _, prior| Ok(
                prior.then_some(*prior)
            ))
            .unwrap(),
        FrontierStatus::Compatible { step: 2, paths: 1 }
    );
    let path = frontier.example_path().unwrap();
    assert!(point(&path.initial).hidden);
    assert_eq!(path.steps[0].action, "clear");
    assert_eq!(path.steps[1].action, STUTTER_ACTION);
    assert_eq!(path.steps[0].destination, path.steps[1].destination);
    assert!(instance.verify_compatible_path(&path, LIMIT).is_ok());
    let mut forged = path;
    forged.steps[1]
        .arguments
        .push(Binding::new("unexpected", Value::Bool(true)));
    assert!(matches!(instance.verify_compatible_path(&forged, LIMIT),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::InvalidReplay));
}

#[test]
fn individually_reachable_observations_cannot_be_spliced() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut frontier = instance
        .observation_frontier(LIMIT, 16, |_| Ok(Some(())))
        .unwrap();
    assert_eq!(
        frontier
            .advance(&[FrontierCall::named("idle", [])], |_, _, target, _| Ok(
                point(target).hidden.then_some(())
            ))
            .unwrap(),
        FrontierStatus::Compatible { step: 1, paths: 1 }
    );
    assert_eq!(frontier.example_path().unwrap().steps[0].action, "idle");
    assert_eq!(
        frontier
            .advance(&[FrontierCall::Stutter], |_, _, target, _| Ok((!point(
                target
            )
            .hidden)
                .then_some(())))
            .unwrap(),
        FrontierStatus::Mismatch { step: 2 }
    );
    assert!(frontier.example_path().is_none());
    let empty = instance
        .observation_frontier(LIMIT, 16, |_| Ok(None::<()>))
        .unwrap();
    assert_eq!(empty.status(), FrontierStatus::Mismatch { step: 0 });
}

#[test]
fn resource_cutoffs_never_claim_a_partial_frontier_is_empty_or_complete() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let call = [FrontierCall::named("expose", [])];
    let initial = FrontierStatus::Compatible { step: 0, paths: 2 };
    for accept in [true, false] {
        let observation = |_: &State, _: &FrontierCall, target: &State, _: &()| {
            Ok((accept && point(target).ready).then_some(()))
        };
        let mut complete = instance
            .observation_frontier(LIMIT, 16, |_| Ok(Some(())))
            .unwrap();
        let expected = if accept {
            FrontierStatus::Compatible { step: 1, paths: 1 }
        } else {
            FrontierStatus::Mismatch { step: 1 }
        };
        assert_eq!(complete.advance(&call, observation).unwrap(), expected);
        let limit = complete.work();
        let mut short = instance
            .observation_frontier(limit - 1, 16, |_| Ok(Some(())))
            .unwrap();
        assert_eq!(
            short.advance(&call, observation).unwrap(),
            FrontierStatus::Unresolved { step: 1 }
        );
        assert_eq!(short.status(), initial);
        assert_eq!(short.work(), limit - 1);
        let mut exact = instance
            .observation_frontier(limit, 16, |_| Ok(Some(())))
            .unwrap();
        assert_eq!(exact.advance(&call, observation).unwrap(), expected);
    }

    let mut narrow = instance
        .observation_frontier(LIMIT, 1, |state| Ok((!point(state).hidden).then_some(())))
        .unwrap();
    assert_eq!(
        narrow
            .advance(&[FrontierCall::named("choose", [])], |_, _, _, _| Ok(Some(
                ()
            )))
            .unwrap(),
        FrontierStatus::Unresolved { step: 1 }
    );
    assert_eq!(
        narrow.status(),
        FrontierStatus::Compatible { step: 0, paths: 1 }
    );
}

#[test]
fn partial_evaluation_and_invalid_arguments_preserve_the_old_frontier() {
    let source = MODEL
        .replace("var ready: Bool", "var ready: Bool\nvar q: Seq<Bool, 1>")
        .replace("init { not ready }", "init { not ready and q == [] }")
        .replace(
            "when hidden { ready := true }",
            "when if hidden then head(q) else true { ready := true }",
        );
    let document = prepare(&source).unwrap();
    let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut frontier = instance
        .observation_frontier(LIMIT, 16, |_| Ok(Some(())))
        .unwrap();
    assert!(matches!(
        frontier.advance(
            &[FrontierCall::named(
                "expose",
                [Binding::new("unexpected", Value::Bool(false))]
            )],
            |_, _, _, _| Ok(Some(()))
        ),
        Err(SessionError::InvalidCall(_))
    ));
    assert!(matches!(
        frontier.command_enabled(&[FrontierCall::named("idle", []), FrontierCall::named("expose", [])]),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Evaluation
            && error.message.contains("EmptyHead")
    ));
    assert!(matches!(
        frontier.advance(&[FrontierCall::named("expose", [])], |_, _, _, _| Ok(Some(()))),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Evaluation
            && error.message.contains("EmptyHead")
    ));
    assert_eq!(
        frontier.status(),
        FrontierStatus::Compatible { step: 0, paths: 2 }
    );
}

fn destinations(source: Point, input: usize) -> Vec<Point> {
    match input {
        0 if source.hidden => vec![Point {
            ready: true,
            ..source
        }],
        0 => Vec::new(),
        1 => vec![Point {
            hidden: false,
            ready: false,
        }],
        2 => vec![
            Point {
                hidden: false,
                ..source
            },
            Point {
                hidden: true,
                ..source
            },
        ],
        _ => vec![source],
    }
}

fn allowed(state: Point, hidden: Option<bool>, ready: Option<bool>) -> bool {
    hidden.is_none_or(|hidden| state.hidden == hidden)
        && ready.is_none_or(|ready| state.ready == ready)
}

proptest! {
    #[test]
    fn frontier_matches_independent_finite_path_enumeration(
        input in prop::collection::vec((0usize..4, proptest::option::of(any::<bool>()), proptest::option::of(any::<bool>())), 0..8)
    ) {
        let document = prepare(MODEL).unwrap();
        let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
        let instance = model.bind(None, LIMIT).unwrap();
        let mut frontier = instance.observation_frontier(LIMIT, 512, |state| Ok(Some(point(state).hidden))).unwrap();
        let mut operation = instance.observation_frontier(LIMIT, 512, |state| Ok(Some(point(state).hidden))).unwrap();
        let mut reference = [false, true].map(|hidden| (Point { hidden, ready: false }, hidden)).to_vec();
        for (step, (call, hidden, ready)) in input.into_iter().enumerate() {
            let calls = [match call {
                0 => FrontierCall::named("expose", []),
                1 => FrontierCall::named("clear", []),
                2 => FrontierCall::named("choose", []),
                _ => FrontierCall::Stutter,
            }];
            prop_assert_eq!(
                frontier.command_enabled(&calls).unwrap(),
                reference.iter().all(|(src, _)| !destinations(*src, call).is_empty()),
            );
            prop_assert_eq!(frontier.work(), {
                operation.command_enabled(&calls).unwrap();
                operation.work()
            });
            reference = reference.into_iter().flat_map(|(src, history)|
                destinations(src, call).into_iter().filter(|dest| allowed(*dest, hidden, ready))
                    .map(move |dest| (dest, history))
            ).collect();
            let status = frontier.advance(&calls, |_, _, state, prior|
                Ok(allowed(point(state), hidden, ready).then_some(*prior))).unwrap();
            let operation_status = operation.advance_operation(&calls, &[], 0, |_, _, _, state, prior|
                Ok(OperationObservation::Finished(allowed(point(state), hidden, ready).then_some(*prior)))).unwrap();
            prop_assert_eq!(operation_status, status);
            prop_assert_eq!(operation.work(), frontier.work());
            prop_assert_eq!(operation.example_operation_path(), frontier.example_operation_path());
            if reference.is_empty() {
                prop_assert_eq!(status, FrontierStatus::Mismatch { step: step + 1 });
                break;
            }
            reference.sort_unstable();
            let mut actual = frontier.histories().map(|(state, prior)| (point(state), *prior)).collect::<Vec<_>>();
            actual.sort_unstable();
            prop_assert_eq!(actual.as_slice(), reference.as_slice());
            prop_assert_eq!(status, FrontierStatus::Compatible { step: step + 1, paths: reference.len() });
            prop_assert!(instance.verify_compatible_path(&frontier.example_path().unwrap(), LIMIT).is_ok());
        }
    }
}

#[test]
fn duplicate_alternatives_do_not_inflate_paths_and_named_no_ops_stay_named() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let mut frontier = instance
        .observation_frontier(LIMIT, 2, |state| Ok((!point(state).hidden).then_some(())))
        .unwrap();
    assert!(matches!(
        frontier.advance(&[FrontierCall::Stutter, FrontierCall::Stutter], |_, _, _, _| Ok(Some(()))),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Input
    ));
    assert_eq!(
        frontier.status(),
        FrontierStatus::Compatible { step: 0, paths: 1 }
    );
    assert_eq!(
        frontier
            .advance(
                &[FrontierCall::named("idle", []), FrontierCall::Stutter],
                |_, _, _, _| Ok(Some(()))
            )
            .unwrap(),
        FrontierStatus::Compatible { step: 1, paths: 2 }
    );
    assert_eq!(frontier.example_path().unwrap().steps[0].action, "idle");
}

#[test]
fn initial_observations_can_filter_more_rows_than_the_session_listing_cap() {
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
    let frontier = instance
        .observation_frontier(LIMIT, 1, |state| {
            Ok(state
                .iter()
                .all(|b| b.value == Value::Bool(true))
                .then_some(()))
        })
        .unwrap();
    assert_eq!(
        frontier.status(),
        FrontierStatus::Compatible { step: 0, paths: 1 }
    );
    assert!(
        instance
            .verify_compatible_path(&frontier.example_path().unwrap(), LIMIT)
            .is_ok()
    );
}

#[test]
fn preflight_requires_a_complete_result_before_dispatch() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let expose = FrontierCall::named("expose", []);
    let alternatives = [expose.clone(), FrontierCall::named("idle", [])];
    let open = |limit| {
        instance
            .observation_frontier(limit, 16, |_| Ok(Some(())))
            .unwrap()
    };
    let full = open(LIMIT);
    assert!(!full.command_enabled(std::slice::from_ref(&expose)).unwrap());
    let complete = open(LIMIT);
    assert!(complete.command_enabled(&alternatives).unwrap());
    let required = complete.work();
    let one_short = open(required - 1);
    assert!(matches!(
        one_short.command_enabled(&alternatives),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff
    ));
    assert_eq!(
        one_short.status(),
        FrontierStatus::Compatible { step: 0, paths: 2 }
    );
    assert!(open(required).command_enabled(&alternatives).unwrap());

    let no_history = instance
        .observation_frontier(LIMIT, 16, |_| Ok(None::<()>))
        .unwrap();
    assert!(!no_history.command_enabled(&alternatives).unwrap());
}
