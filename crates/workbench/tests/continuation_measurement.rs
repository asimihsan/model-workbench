// SPDX-License-Identifier: MPL-2.0

#![cfg(feature = "instrumentation")]

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use model_workbench::observe::{Event, Phase, with_observer};
use model_workbench::{
    ContinuationOutcome, ReplayOptions, TemporalContinuationRequest, TemporalContinuationSession,
    Value, check, continue_temporal, encode_trace, prepare, replay,
};

const SOURCE: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");
const SCENARIO: &str = "ScheduledRetry";
const PROPERTY: &str = "DeliveredAfterAcceptance";
const REPEATS: u32 = 30;

#[derive(Default)]
struct Timing {
    start: Cell<Option<Instant>>,
    total: Cell<Duration>,
    calls: Cell<u32>,
}

impl Timing {
    fn record(&self, event: Event) {
        match event {
            Event::Begin(_) => assert!(self.start.replace(Some(Instant::now())).is_none()),
            Event::End(_) => {
                let begin = self.start.take().unwrap();
                self.total.set(self.total.get() + begin.elapsed());
                self.calls.set(self.calls.get() + 1);
            }
        }
    }
}

#[test]
#[ignore = "explicit fresh-process measurement"]
fn measure_order_retry_continuation() {
    let orders: usize = std::env::var("CONTINUATION_ORDERS")
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=3).contains(&orders));
    let mode = std::env::var("CONTINUATION_MODE").unwrap();
    assert!(matches!(mode.as_str(), "fresh" | "warm" | "parity"));
    let warm = mode == "warm";
    let names = ["parcel", "crate", "envelope"][..orders].join(", ");
    let source = SOURCE.replace(
        "scope Order = {parcel}",
        &format!("scope Order = {{{names}}}"),
    );
    let document = prepare(&source).unwrap();
    let options = ReplayOptions::default();
    let original = check(&document, SCENARIO, PROPERTY, None).unwrap();
    let trace = encode_trace(&original).unwrap();
    let witness = original.witness.unwrap();
    let through = witness
        .steps
        .iter()
        .position(|step| step.action == "attempt")
        .unwrap();
    let mut selected = witness.steps[through].clone();
    let order = &selected.arguments[0].value;
    let Value::Map(statuses) = &mut selected.destination[0].value else {
        panic!("expected a status map");
    };
    let Some((_, Value::Atom(status))) = statuses.iter_mut().find(|(key, _)| key == order) else {
        panic!("expected a status for the attempted order");
    };
    status.name = "RetryQueued".into();
    let instance = original.instance.unwrap();
    let request = TemporalContinuationRequest {
        trace: &trace,
        scenario: SCENARIO,
        property: PROPERTY,
        instance: &instance,
        through,
        selected: &selected,
    };
    replay(&document, &trace, None).unwrap();
    assert_eq!(original.stats.states, 5u64.pow(orders as u32));
    assert_eq!(
        original.stats.named_edges,
        orders as u64 * original.stats.states
    );
    let make_session = || {
        TemporalContinuationSession::new(&document, SCENARIO, PROPERTY, options.storage).unwrap()
    };

    if mode == "parity" {
        let expected = continue_temporal(&document, &request, &options).unwrap();
        assert_eq!(expected.outcome, ContinuationOutcome::NoFairFailure);
        let mut session = make_session();
        assert_eq!(session.check(&request, None).unwrap(), expected);
        for limit in [expected.work - 1, expected.work] {
            let limited = ReplayOptions {
                work_limit: Some(limit),
                ..options.clone()
            };
            let fresh = continue_temporal(&document, &request, &limited).unwrap();
            assert_eq!(session.check(&request, Some(limit)).unwrap(), fresh);
            assert_eq!(
                fresh.outcome,
                if limit == expected.work {
                    ContinuationOutcome::NoFairFailure
                } else {
                    ContinuationOutcome::Cutoff
                },
            );
        }
        println!(
            "\ncontinuation_parity orders={orders} work={}",
            expected.work
        );
        return;
    }

    let mut session = warm.then(make_session);
    let expected = if let Some(session) = &mut session {
        session.check(&request, None).unwrap()
    } else {
        continue_temporal(&document, &request, &options).unwrap()
    };
    assert_eq!(expected.outcome, ContinuationOutcome::NoFairFailure);

    let graph = Timing::default();
    let branch = Timing::default();
    let timing = Rc::new((graph, branch));
    let observed = Rc::clone(&timing);
    let observer = Rc::new(move |event| match event {
        Event::Begin(Phase::TemporalGraph) | Event::End(Phase::TemporalGraph) => {
            observed.0.record(event)
        }
        Event::Begin(Phase::TemporalContinuation) | Event::End(Phase::TemporalContinuation) => {
            observed.1.record(event)
        }
        _ => {}
    });
    let started = Instant::now();
    with_observer(observer, || {
        for _ in 0..REPEATS {
            let actual = if let Some(session) = &mut session {
                session.check(&request, None).unwrap()
            } else {
                continue_temporal(&document, &request, &options).unwrap()
            };
            assert_eq!(actual, expected);
        }
    });
    let elapsed = started.elapsed();
    let hits = session
        .as_ref()
        .map_or(0, |session| session.graph_stats().hits);
    assert_eq!(hits, if warm { REPEATS as usize } else { 0 });
    let (graph, branch) = &*timing;
    assert_eq!(graph.calls.get(), if warm { 0 } else { REPEATS });
    assert_eq!(branch.calls.get(), REPEATS);
    println!(
        "\ncontinuation orders={orders} warm={warm} repeats={REPEATS} states={} edges={} work={} hits={hits} elapsed_ns={} graph_ns={} branch_ns={}",
        original.stats.states,
        original.stats.named_edges,
        expected.work,
        elapsed.as_nanos(),
        graph.total.get().as_nanos(),
        branch.total.get().as_nanos()
    );
}
