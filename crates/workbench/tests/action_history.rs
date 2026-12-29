#![cfg(feature = "model-session-study")]

use model_workbench::{
    ACTION_HISTORY_STAGE_LIMIT, ActionHistoryFinding, ActionHistoryPattern, Atom, Binding,
    DiagnosticKind, HistoryStage, SessionCall, SessionError, SessionModel, Value, prepare,
};
use proptest::prelude::*;

#[path = "action_history/membership.rs"]
mod membership;

#[path = "action_history/outstanding.rs"]
mod outstanding;

const LIMIT: u64 = 1_000_000;
const SOURCE: &str = include_str!("../../../examples/event-recovery/event_recovery.model");

fn stage(action: &str, parameter: &str) -> HistoryStage {
    HistoryStage {
        action: action.into(),
        identity_parameter: parameter.into(),
    }
}

fn pattern(stages: &[(&str, &str)]) -> ActionHistoryPattern {
    ActionHistoryPattern {
        identity: Atom {
            sort: "Event".into(),
            name: "Alpha".into(),
        },
        stages: stages
            .iter()
            .map(|&(action, parameter)| stage(action, parameter))
            .collect(),
    }
}

fn call(action: &str, parameter: &str, event: &str) -> SessionCall {
    SessionCall::new(
        action,
        [Binding::new(parameter, Value::atom("Event", event))],
    )
}

fn recovery_pattern() -> ActionHistoryPattern {
    pattern(&[
        ("dropEvent", "event"),
        ("requestReplay", "event"),
        ("showReplay", "delivery"),
    ])
}

#[test]
fn recovery_must_follow_the_same_drop_and_use_the_selected_delivery_source() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let drop = call("dropEvent", "event", "Alpha");
    let request = call("requestReplay", "event", "Alpha");
    let deliver = call("showReplay", "delivery", "Alpha");
    for (calls, expected) in [
        (
            vec![drop.clone(), request.clone(), deliver.clone()],
            ActionHistoryFinding::Matched {
                steps: vec![1, 2, 3],
            },
        ),
        (
            vec![deliver.clone(), drop.clone(), request.clone()],
            ActionHistoryFinding::AbsentInPrefix,
        ),
        (
            vec![
                drop.clone(),
                request.clone(),
                call("showReplay", "delivery", "Beta"),
            ],
            ActionHistoryFinding::AbsentInPrefix,
        ),
        (
            vec![
                drop.clone(),
                request.clone(),
                call("showSnapshot", "item", "Alpha"),
            ],
            ActionHistoryFinding::AbsentInPrefix,
        ),
        (
            vec![
                drop.clone(),
                call("requestReplay", "event", "Beta"),
                request.clone(),
                deliver.clone(),
            ],
            ActionHistoryFinding::Matched {
                steps: vec![1, 3, 4],
            },
        ),
    ] {
        let run = bound.run(None, &calls, LIMIT).unwrap();
        assert!(run.failure.is_none(), "{run:?}");
        let report = bound
            .match_action_history(&run.prefix, &recovery_pattern(), LIMIT, 20)
            .unwrap();
        assert_eq!(report.finding, expected, "{calls:?}");
        assert_eq!(report.observed_steps, calls.len());
    }

    let model = SessionModel::prepare(&document, "Disabled", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let run = bound
        .run(
            None,
            &[drop, call("showSnapshot", "item", "Alpha"), request],
            LIMIT,
        )
        .unwrap();
    assert!(matches!(
        run.failure
            .as_ref()
            .map(|failure| (failure.call, &failure.error)),
        Some((2, SessionError::Disabled))
    ));
    let report = bound
        .match_action_history(&run.prefix, &recovery_pattern(), LIMIT, 20)
        .unwrap();
    assert_eq!(report.finding, ActionHistoryFinding::AbsentInPrefix);
    assert_eq!(report.prefix_steps, 2);
}

#[test]
fn the_selected_parameter_and_distinct_transition_positions_matter() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let forward = SessionCall::new(
        "forward",
        [
            Binding::new("sender", Value::atom("Event", "Alpha")),
            Binding::new("recipient", Value::atom("Event", "Beta")),
        ],
    );
    let replay = call("requestReplay", "event", "Alpha");
    let run = bound
        .run(None, &[forward, replay.clone(), replay], LIMIT)
        .unwrap();
    for (selector, expected) in [
        ("sender", ActionHistoryFinding::Matched { steps: vec![1] }),
        ("recipient", ActionHistoryFinding::AbsentInPrefix),
    ] {
        let report = bound
            .match_action_history(&run.prefix, &pattern(&[("forward", selector)]), LIMIT, 6)
            .unwrap();
        assert_eq!(report.finding, expected);
    }
    let repeated = pattern(&[("requestReplay", "event"), ("requestReplay", "event")]);
    assert_eq!(
        bound
            .match_action_history(&run.prefix, &repeated, LIMIT, 2)
            .unwrap()
            .finding,
        ActionHistoryFinding::ObservationLimit,
    );
    assert_eq!(
        bound
            .match_action_history(&run.prefix, &repeated, LIMIT, 3)
            .unwrap()
            .finding,
        ActionHistoryFinding::Matched { steps: vec![2, 3] },
    );
}

#[test]
fn an_early_match_requires_a_valid_suffix_and_has_an_exact_replay_budget() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let sequence = [
        call("dropEvent", "event", "Alpha"),
        call("requestReplay", "event", "Alpha"),
        call("showReplay", "delivery", "Alpha"),
        call("showSnapshot", "item", "Beta"),
    ];
    let mut run = bound.run(None, &sequence, LIMIT).unwrap();
    let exact = bound.verify_prefix(&run.prefix, LIMIT).unwrap();
    let report = bound
        .match_action_history(&run.prefix, &recovery_pattern(), exact, 3)
        .unwrap();
    assert_eq!(
        report.finding,
        ActionHistoryFinding::Matched {
            steps: vec![1, 2, 3]
        }
    );
    assert_eq!(report.model_work, exact);
    assert_eq!((report.observed_steps, report.prefix_steps), (3, 4));
    assert!(matches!(
        bound.match_action_history(&run.prefix, &recovery_pattern(), exact - 1, 3),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff
    ));

    run.prefix.steps[3].transition.arguments[0].value = Value::atom("Event", "Alpha");
    assert!(matches!(
        bound.match_action_history(&run.prefix, &recovery_pattern(), LIMIT, 3),
        Err(SessionError::InvalidDestination)
    ));
}

#[test]
fn invalid_selectors_fail_even_without_observation_budget() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let run = bound.run(None, &[], LIMIT).unwrap();
    let mut wrong_atom = recovery_pattern();
    wrong_atom.identity.name = "Missing".into();
    for invalid in [
        pattern(&[]),
        pattern(&[("requestReplay", "event"); ACTION_HISTORY_STAGE_LIMIT + 1]),
        pattern(&[("absent", "event")]),
        pattern(&[("showReplay", "event")]),
        pattern(&[("snapshotMarker", "snapshot")]),
        wrong_atom,
    ] {
        assert!(
            matches!(
                bound.match_action_history(&run.prefix, &invalid, LIMIT, 0),
                Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Input
            ),
            "{invalid:?}"
        );
    }
}

const ACTIONS: [(&str, &str); 4] = [
    ("dropEvent", "event"),
    ("requestReplay", "event"),
    ("showReplay", "delivery"),
    ("showSnapshot", "item"),
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn greedy_matching_agrees_with_exhaustive_position_choices(
        trace in prop::collection::vec((0usize..4, any::<bool>()), 0..9),
        selectors in prop::collection::vec(0usize..4, 1..5),
        observation_limit in 0usize..10,
    ) {
        let document = prepare(SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
        let bound = model.bind(None, LIMIT).unwrap();
        let calls = trace.iter().map(|&(action, alpha)| {
            let (name, parameter) = ACTIONS[action];
            call(name, parameter, if alpha { "Alpha" } else { "Beta" })
        }).collect::<Vec<_>>();
        let query = pattern(&selectors.iter().map(|&action| ACTIONS[action]).collect::<Vec<_>>());
        let run = bound.run(None, &calls, LIMIT).unwrap();
        prop_assert!(run.failure.is_none());
        let observed = observation_limit.min(trace.len());
        let expected = (0usize..1usize << observed)
            .filter(|mask| mask.count_ones() as usize == selectors.len())
            .map(|mask| (0..observed).filter(|index| mask & (1 << index) != 0).collect::<Vec<_>>())
            .filter(|positions| positions.iter().zip(&selectors)
                .all(|(&index, &selector)| trace[index] == (selector, true)))
            .min()
            .map(|steps| ActionHistoryFinding::Matched {
                steps: steps.into_iter().map(|index| index + 1).collect(),
            })
            .unwrap_or(if trace.len() == observed {
                ActionHistoryFinding::AbsentInPrefix
            } else {
                ActionHistoryFinding::ObservationLimit
            });

        let report = bound.match_action_history(&run.prefix, &query, LIMIT, observation_limit).unwrap();
        prop_assert_eq!(report.finding, expected);
        prop_assert_eq!(report.observed_steps, observed);
    }


}

#[test]
fn the_same_pattern_api_tracks_request_identity_through_inbox_recovery() {
    let source = include_str!("../../../examples/durable-inbox/durable_inbox.model");
    let document = prepare(source).unwrap();
    let model = SessionModel::prepare(&document, "Safe", "AtMostOnce").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let first =
        |action| SessionCall::new(action, [Binding::new("r", Value::atom("Request", "First"))]);
    let calls = [
        first("submit"),
        first("commit"),
        SessionCall::new("crash", []),
        SessionCall::new("recover", []),
        first("duplicate"),
        first("ack"),
    ];
    let run = bound.run(None, &calls, LIMIT).unwrap();
    assert!(run.failure.is_none(), "{run:?}");
    let mut expectation = pattern(&[
        ("submit", "r"),
        ("commit", "r"),
        ("duplicate", "r"),
        ("ack", "r"),
    ]);
    expectation.identity = Atom {
        sort: "Request".into(),
        name: "First".into(),
    };
    assert_eq!(
        bound
            .match_action_history(&run.prefix, &expectation, LIMIT, calls.len())
            .unwrap()
            .finding,
        ActionHistoryFinding::Matched {
            steps: vec![1, 2, 5, 6]
        },
    );
    expectation.identity.name = "Second".into();
    assert_eq!(
        bound
            .match_action_history(&run.prefix, &expectation, LIMIT, calls.len())
            .unwrap()
            .finding,
        ActionHistoryFinding::AbsentInPrefix,
    );
}

#[path = "action_history/pages.rs"]
mod pages;
