use model_workbench::{
    HistoryMembershipChange, HistoryStatus, HistoryUpdate, MembershipDirection, State, Step,
    state_field,
};

use super::*;

#[derive(Clone, Copy)]
enum Recovery {
    Idle,
    Dropped,
    Requested,
}

fn contains_alpha(state: &State, field: &str) -> bool {
    let Some(Value::Set(members)) = state_field(state, field) else {
        unreachable!("the fixture declares a set of events");
    };
    members.iter().any(is_alpha)
}

fn is_alpha(value: &Value) -> bool {
    matches!(value, Value::Atom(atom) if atom.sort == "Event" && atom.name == "Alpha")
}

fn observe_recovery(history: Recovery, source: &State, step: &Step) -> HistoryUpdate<Recovery> {
    let was_outstanding = contains_alpha(source, "dropped");
    let still_outstanding = contains_alpha(&step.destination, "dropped");
    let acts_on_alpha = step
        .arguments
        .first()
        .is_some_and(|argument| is_alpha(&argument.value));

    let recovered = matches!(history, Recovery::Requested)
        && was_outstanding
        && step.action == "showReplay"
        && acts_on_alpha
        && !contains_alpha(source, "visible")
        && contains_alpha(&step.destination, "visible");

    let history = match (still_outstanding, history, step.action.as_str()) {
        (false, _, _) => Recovery::Idle,
        (true, Recovery::Idle, "dropEvent") if !was_outstanding && acts_on_alpha => {
            Recovery::Dropped
        }
        (true, Recovery::Dropped, "requestReplay") if acts_on_alpha => Recovery::Requested,
        _ => history,
    };
    HistoryUpdate {
        history,
        alarm: recovered,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Drop,
    Forget,
    Request,
    Replay,
    Snapshot,
}

impl Event {
    fn call(self, identity: &str) -> SessionCall {
        let (action, parameter) = match self {
            Self::Drop => ("dropEvent", "event"),
            Self::Forget => ("forgetDrop", "event"),
            Self::Request => ("requestReplay", "event"),
            Self::Replay => ("showReplay", "delivery"),
            Self::Snapshot => ("showSnapshot", "item"),
        };
        call(action, parameter, identity)
    }
}

#[test]
fn interrupted_recovery_cannot_reuse_a_request_from_the_old_episode() {
    use Event::*;

    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let cases: &[(&[Event], Option<usize>)] = &[
        (&[Drop, Request, Forget, Drop, Replay], None),
        (&[Drop, Request, Forget, Replay], None),
        (&[Drop, Request, Forget, Drop, Request, Replay], Some(6)),
        (&[Drop, Request, Drop, Replay], Some(4)),
        (&[Request, Drop, Replay], None),
        (&[Drop, Request, Snapshot, Replay], None),
    ];
    for &(events, expected) in cases {
        let calls = events
            .iter()
            .map(|event| event.call("Alpha"))
            .collect::<Vec<_>>();
        let run = bound.run(None, &calls, LIMIT).unwrap();
        assert!(run.failure.is_none(), "{events:?}");
        let report = bound
            .observe_history(
                &run.prefix,
                LIMIT,
                events.len(),
                |_| Recovery::Idle,
                observe_recovery,
            )
            .unwrap();
        assert_eq!(report.status, HistoryStatus::Complete);
        assert_eq!(report.first_alarm, expected, "{events:?}");

        if events == [Drop, Request, Forget, Drop, Replay] {
            let changes = [
                HistoryMembershipChange {
                    stage: 1,
                    variable: "dropped".into(),
                    direction: MembershipDirection::Added,
                },
                HistoryMembershipChange {
                    stage: 3,
                    variable: "visible".into(),
                    direction: MembershipDirection::Added,
                },
            ];
            let stages = bound
                .match_action_history_with_membership(
                    &run.prefix,
                    &recovery_pattern(),
                    &changes,
                    LIMIT,
                    events.len(),
                )
                .unwrap();
            assert_eq!(
                stages.finding,
                ActionHistoryFinding::Matched {
                    steps: vec![1, 2, 5]
                }
            );
        }
    }
}

#[test]
fn forgetting_beta_preserves_alphas_outstanding_request() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let calls = [
        Event::Drop.call("Alpha"),
        Event::Request.call("Alpha"),
        Event::Drop.call("Beta"),
        Event::Forget.call("Beta"),
        Event::Replay.call("Alpha"),
    ];
    let run = bound.run(None, &calls, LIMIT).unwrap();
    assert!(run.failure.is_none());
    let report = bound
        .observe_history(
            &run.prefix,
            LIMIT,
            calls.len(),
            |_| Recovery::Idle,
            observe_recovery,
        )
        .unwrap();
    assert_eq!(report.first_alarm, Some(5));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn recovery_observation_agrees_with_the_episode_containing_first_visibility(
        events in prop::collection::vec(
            (prop::sample::select(vec![Event::Drop, Event::Forget, Event::Request, Event::Replay, Event::Snapshot]), any::<bool>()),
            0..13,
        ),
        allowance in 0usize..14,
    ) {
        use Event::*;

        let document = prepare(SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
        let bound = model.bind(None, LIMIT).unwrap();
        let calls = events.iter().map(|&(event, alpha)| {
            event.call(if alpha { "Alpha" } else { "Beta" })
        }).collect::<Vec<_>>();
        let run = bound.run(None, &calls, LIMIT).unwrap();
        prop_assert!(run.failure.is_none());

        let observed = allowance.min(events.len());
        let alpha = events[..observed].iter().enumerate()
            .filter_map(|(index, &(event, alpha))| alpha.then_some((index + 1, event)))
            .collect::<Vec<_>>();
        let expected = alpha.iter()
            .position(|(_, event)| matches!(event, Replay | Snapshot))
            .and_then(|first_visible| {
                let (step, source) = alpha[first_visible];
                let episode = alpha[..first_visible].rsplit(|(_, event)| *event == Forget).next().unwrap();
                let has_drop_then_request = episode.iter().enumerate().any(|(index, (_, event))| {
                    *event == Drop && episode[index + 1..].iter().any(|(_, later)| *later == Request)
                });
                (source == Replay && has_drop_then_request).then_some(step)
            });
        let report = bound
            .observe_history(&run.prefix, LIMIT, allowance, |_| Recovery::Idle, observe_recovery)
            .unwrap();
        prop_assert_eq!(report.first_alarm, expected);
        prop_assert_eq!(report.observed_steps, observed);
        prop_assert_eq!(report.status, if observed < events.len() {
            HistoryStatus::StepLimit
        } else {
            HistoryStatus::Complete
        });
    }
}
