use model_workbench::{
    AcknowledgementGeneration, AtMostOnce, Binding, FencingOrder, HistoryStatus, HistoryUpdate,
    RequestSlot, ResponseOrder, SessionCall, SessionModel, State, Value, prepare, state_field,
};
use proptest::prelude::*;

use super::LIMIT;

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x5afe_077b),
        ..ProptestConfig::default()
    })]
    #[test]
    fn incremental_observers_agree_with_event_history(
        events in prop::collection::vec((0u8..8, 0u8..64, prop_oneof![0u64..4, Just(u64::MAX)]), 0..65)
    ) {
        let mut applied = AtMostOnce::default();
        let mut responses = ResponseOrder::default();
        let mut endpoints = [AcknowledgementGeneration::default(); 2];
        let mut fence = FencingOrder::default();
        let mut prior: Vec<(u8,u8,u64)> = Vec::new();
        for (kind, request, token) in events {
            let slot = RequestSlot::new(request).unwrap();
            let endpoint = usize::from(request % 2);
            match kind {
                0 => {
                    let observed = applied.applied(slot);
                    prop_assert_eq!(observed.alarm, prior.iter().any(|&(event, id, _)| event == 0 && id == request));
                    applied = observed.history;
                }
                1 => responses = responses.requested(slot),
                2 => {
                    let observed = responses.replied(slot);
                    let had_request = prior.iter().rev()
                        .find(|&&(event, id, _)| (event == 1 || event == 2) && id == request)
                        .is_some_and(|&(event, _, _)| event == 1);
                    prop_assert_eq!(observed.alarm, !had_request);
                    responses = observed.history;
                }
                3 => endpoints[endpoint] = AcknowledgementGeneration::opened(token),
                4 => {
                    let observed = endpoints[endpoint].accepted(token);
                    let latest = prior.iter().rev()
                        .find(|&&(event, id, _)| (event == 3 || event == 5) && usize::from(id % 2) == endpoint)
                        .and_then(|&(event, _, generation)| (event == 3).then_some(generation));
                    prop_assert_eq!(observed.alarm, latest != Some(token));
                    endpoints[endpoint] = observed.history;
                }
                5 => endpoints[endpoint] = AcknowledgementGeneration::default(),
                6 => {
                    let observed = fence.accepted(token);
                    prop_assert_eq!(observed.alarm, prior.iter().any(|&(event, _, previous)| event == 6 && previous > token));
                    fence = observed.history;
                }
                _ => {} // An application restart leaves the external observers intact.
            }
            prior.push((kind, request, token));
        }
    }
}

#[test]
fn slot_limits_distinguish_first_and_last_request() {
    assert!(RequestSlot::new(64).is_none());
    assert!(RequestSlot::new(u8::MAX).is_none());
    let first = RequestSlot::new(0).unwrap();
    let last = RequestSlot::new(63).unwrap();
    let first_seen = AtMostOnce::default().applied(first);
    assert!(!first_seen.alarm);
    let both = first_seen.history.applied(last);
    assert!(!both.alarm);
    assert!(both.history.applied(first).alarm);
    assert!(both.history.applied(last).alarm);
}

#[test]
fn replies_consume_only_their_own_pending_request() {
    let first = RequestSlot::new(0).unwrap();
    let second = RequestSlot::new(63).unwrap();
    let pending = ResponseOrder::default()
        .requested(first)
        .requested(second)
        .requested(first);
    let reply = pending.replied(first);
    assert!(!reply.alarm);
    let repeated = reply.history.replied(first);
    assert!(repeated.alarm);
    assert!(!repeated.history.replied(second).alarm);
}

fn epoch(state: &State, field: &str) -> u64 {
    let Some(Value::Atom(atom)) = state_field(state, field) else {
        panic!("missing epoch");
    };
    assert_eq!(atom.sort, "Epoch");
    match atom.name.as_str() {
        "Zero" => 0,
        "One" => 1,
        "Two" => 2,
        _ => panic!("unexpected epoch {atom:?}"),
    }
}

#[test]
fn fencing_monitor_retains_a_newer_accepted_token_across_restart() {
    let source = include_str!("../../../../examples/fencing/fencing.model");
    let document = prepare(source).unwrap();
    let call = |action, client| {
        SessionCall::new(action, [Binding::new("c", Value::atom("Client", client))])
    };
    let calls = [
        call("publish", "Alice"),
        call("deliver", "Alice"),
        call("publish", "Alice"),
        SessionCall::new("expire", []),
        SessionCall::new("grant", []),
        SessionCall::new("fence", []),
        SessionCall::new("restart", []),
        call("deliver", "Alice"),
    ];
    for (scenario, alarm) in [
        ("Safe", None),
        ("LeaseOnly", Some(8)),
        ("VolatileFence", Some(8)),
    ] {
        let model = SessionModel::prepare(&document, scenario, "NoStaleWrites").unwrap();
        let bound = model.bind(None, LIMIT).unwrap();
        let execution = bound.run(None, &calls, LIMIT).unwrap();
        assert!(execution.failure.is_none());
        let observed = bound
            .observe_history(
                &execution.prefix,
                LIMIT,
                calls.len(),
                |_| FencingOrder::default(),
                |history, _, step| {
                    if step.action == "fence" {
                        return history.accepted(epoch(&step.destination, "acknowledged"));
                    }
                    if step.action == "deliver" {
                        assert_eq!(step.arguments[0].value, Value::atom("Client", "Alice"));
                        // This model stores the caller's token for every accepted write.
                        // A rejection retains a higher token. The applied value may be unchanged.
                        if epoch(&step.destination, "stored") == 1 {
                            return history.accepted(1);
                        }
                    }
                    HistoryUpdate {
                        history,
                        alarm: false,
                    }
                },
            )
            .unwrap();
        assert_eq!(observed.status, HistoryStatus::Complete);
        assert_eq!(observed.first_alarm, alarm, "{scenario}");
        assert_eq!(execution.prefix.steps[7].invariant, alarm.is_none());
        assert_eq!(
            epoch(&execution.prefix.steps[7].transition.destination, "applied"),
            1
        );
    }
}

#[test]
fn generation_monitor_distinguishes_rejected_and_accepted_old_acknowledgements() {
    let source = include_str!("../../../../examples/replay-identity/replay_identity.model");
    let document = prepare(source).unwrap();
    let calls = [
        "sendOriginalSecond",
        "requestReset",
        "acceptReset",
        "crash",
        "restart",
        "reconnect",
        "replayFirst",
        "receiveOriginalAck",
    ]
    .map(|action| SessionCall::new(action, []));
    for (scenario, alarm) in [("Bound", None), ("Unbound", Some(8))] {
        let model = SessionModel::prepare(&document, scenario, "CursorWithinReplay").unwrap();
        let bound = model.bind(None, LIMIT).unwrap();
        let execution = bound.run(None, &calls, LIMIT).unwrap();
        assert!(execution.failure.is_none());
        let observed = bound
            .observe_history(
                &execution.prefix,
                LIMIT,
                calls.len(),
                |_| AcknowledgementGeneration::opened(1),
                |history, _, step| {
                    if step.action == "acceptReset" {
                        return HistoryUpdate {
                            history: AcknowledgementGeneration::opened(2),
                            alarm: false,
                        };
                    }
                    if step.action == "receiveOriginalAck" {
                        let status = state_field(&step.destination, "lastAck").unwrap();
                        let Value::Atom(status) = status else {
                            panic!("missing acknowledgement status")
                        };
                        if matches!(status.name.as_str(), "AcceptedFresh" | "AcceptedStale") {
                            return history.accepted(1);
                        }
                    }
                    HistoryUpdate {
                        history,
                        alarm: false,
                    }
                },
            )
            .unwrap();
        assert_eq!(observed.status, HistoryStatus::Complete);
        assert_eq!(observed.first_alarm, alarm, "{scenario}");
        let final_step = &execution.prefix.steps[7];
        let expected_reply = if alarm.is_none() {
            "Rejected"
        } else {
            "AcceptedStale"
        };
        assert_eq!(
            state_field(&final_step.transition.destination, "lastAck"),
            Some(&Value::atom("Ack", expected_reply))
        );
        assert_eq!(
            state_field(&final_step.transition.destination, "generation"),
            Some(&Value::atom("Generation", "Renewed"))
        );
        assert_eq!(final_step.invariant, alarm.is_none());
    }
}
