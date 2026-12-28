use model_workbench_core::{
    Action, CheckedTemplate, Diagnostic, Expr, Fairness, FairnessKind, Meter, Read, Response,
    ResponseCoverage, Sort, Step, Template, TemporalCoverage, TemporalQuery, TemporalVerdict,
    Value,
};
use proptest::prelude::*;

fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn equals(read: Read, state: u8) -> Expr {
    Expr::Eq(Box::new(Expr::Read(read)), Box::new(boolean(state != 0)))
}

fn matching(mask: u8, read: Read) -> Expr {
    Expr::Or(
        (0..2)
            .filter(|&state| mask & (1 << state) != 0)
            .map(|state| equals(read, state))
            .collect(),
    )
}

fn graph(initial: u8, edges: u8, admitted: bool) -> CheckedTemplate {
    let relation = (0..2)
        .flat_map(|source| (0..2).map(move |target| (source, target)))
        .filter(|&(source, target)| edges & (1 << (2 * source + target)) != 0)
        .map(|(source, target)| {
            Expr::And(vec![
                equals(Read::Current(0), source),
                equals(Read::Next(0), target),
            ])
        })
        .collect();
    Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![boolean(admitted)],
        init: matching(initial, Read::Current(0)),
        actions: vec![Action {
            name: "edge".into(),
            parameters: vec![],
            step: Step::Relation(Expr::Or(relation)),
        }],
    }
    .check()
    .unwrap()
}

fn response(trigger: u8, reply: u8) -> Response {
    Response {
        binders: vec![],
        trigger: matching(trigger, Read::Current(0)),
        response: matching(reply, Read::Current(0)),
    }
}

fn observed(
    model: &CheckedTemplate,
    query: &TemporalQuery,
    pinned: bool,
    cap: Option<u64>,
) -> (TemporalVerdict, TemporalCoverage, u64) {
    let baseline_meter = Meter::new(cap);
    let actual_meter = Meter::new(cap);
    let pins: &[Value] = &[];
    let baseline = if pinned {
        model.run_temporal_pinned(query, pins, &baseline_meter)
    } else {
        model.run_temporal(query, &baseline_meter)
    };
    let (actual, coverage) =
        model.run_temporal_with_coverage(query, pinned.then_some(pins), &actual_meter);
    assert_eq!(actual.verdict, baseline.verdict);
    assert_eq!(actual.stats, baseline.stats);
    assert_eq!(actual.instances, baseline.instances);
    assert_eq!(actual.constants, baseline.constants);
    assert_eq!(actual.fair_instances, baseline.fair_instances);
    assert_eq!(actual_meter.work(), baseline_meter.work());
    (actual.verdict, coverage, actual_meter.work())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn exact_reports_and_coverage_match_two_state_reachability(
        initial in 1u8..4,
        edges in 0u8..16,
        trigger in 0u8..4,
        reply in 0u8..4,
        pinned in any::<bool>(),
    ) {
        // A two-state graph reaches its other vertex in at most one step.
        let mut reachable = initial;
        if initial & 1 != 0 && edges & 0b0010 != 0 {
            reachable |= 2;
        }
        if initial & 2 != 0 && edges & 0b0100 != 0 {
            reachable |= 1;
        }
        let triggers = reachable & trigger;
        let seeds = triggers & !reply;
        let expected = ResponseCoverage {
            no_trigger: u64::from(triggers == 0),
            immediate: u64::from(triggers != 0 && seeds == 0),
            pending: u64::from(seeds != 0),
            pending_seeds: u64::from(seeds.count_ones()),
        };

        let model = graph(initial, edges, true);
        let query = TemporalQuery {
            responses: vec![response(trigger, reply)],
            fairness: vec![],
        };
        let (verdict, complete, full) = observed(&model, &query, pinned, None);
        prop_assert_eq!(complete.responses.as_slice(), std::slice::from_ref(&expected));
        prop_assert_eq!(complete.exhaustive, seeds == 0);
        prop_assert_eq!(matches!(verdict, TemporalVerdict::Violation(_)), seeds != 0);
        for cap in 0..full {
            let (verdict, partial, _) = observed(&model, &query, pinned, Some(cap));
            prop_assert_eq!(verdict, TemporalVerdict::Cutoff);
            prop_assert!(!partial.exhaustive);
            prop_assert_eq!(partial.responses.len(), 1);
            let row = &partial.responses[0];
            prop_assert!(row == &ResponseCoverage::default() || row == &expected);
        }
    }
}

#[test]
fn finished_scan_survives_a_late_cutoff_and_counts_only_trigger_states() {
    // State false triggers. State true can extend the unmet suffix.
    let model = graph(1, 0b0010, true);
    let mut first = response(1, 0);
    first.binders = vec![Sort::Bool];
    first.trigger = Expr::And(vec![Expr::Read(Read::Binding(0)), first.trigger]);
    let query = TemporalQuery {
        responses: vec![first, response(3, 3)],
        fairness: vec![],
    };

    let (verdict, coverage, full) = observed(&model, &query, false, None);
    assert!(matches!(verdict, TemporalVerdict::Violation(_)));
    assert!(!coverage.exhaustive);
    assert_eq!(
        coverage.responses,
        [
            ResponseCoverage {
                no_trigger: 1,
                pending: 1,
                pending_seeds: 1,
                ..Default::default()
            },
            ResponseCoverage::default(),
        ]
    );
    let (cutoff, partial, _) = observed(&model, &query, false, Some(full - 1));
    assert_eq!(cutoff, TemporalVerdict::Cutoff);
    assert_eq!(partial, coverage);
}

#[test]
fn pending_trigger_can_hold_with_fair_delivery() {
    let model = graph(1, 0b0010, true);
    let mut query = TemporalQuery {
        responses: vec![response(1, 2)],
        fairness: vec![],
    };
    for kind in [FairnessKind::Weak, FairnessKind::Strong] {
        query.fairness = vec![Fairness {
            binders: vec![],
            kind,
            action: 0,
            arguments: vec![],
        }];
        let (verdict, coverage, _) = observed(&model, &query, false, None);
        assert_eq!(verdict, TemporalVerdict::Holds);
        assert!(coverage.exhaustive);
        assert_eq!(
            coverage.responses,
            [ResponseCoverage {
                pending: 1,
                pending_seeds: 1,
                ..Default::default()
            }]
        );
    }
}

#[test]
fn empty_response_domain_and_absent_behavior_are_distinct() {
    let mut empty = response(3, 0);
    empty.binders = vec![Sort::Atom {
        name: "Empty".into(),
        size: 0,
    }];
    let query = TemporalQuery {
        responses: vec![empty, response(3, 3)],
        fairness: vec![],
    };
    for (model, expected) in [
        (graph(1, 0, true), TemporalVerdict::Holds),
        (graph(0, 0, true), TemporalVerdict::NoInitialState),
        (graph(1, 0, false), TemporalVerdict::NoInstance),
    ] {
        let (verdict, coverage, _) = observed(&model, &query, false, None);
        assert_eq!(verdict, expected);
        assert_eq!(coverage.exhaustive, expected == TemporalVerdict::Holds);
        assert_eq!(coverage.responses[0], ResponseCoverage::default());
        assert_eq!(
            coverage.responses[1].immediate,
            u64::from(coverage.exhaustive)
        );
    }
}

#[test]
fn coverage_preserves_lazy_responses_and_the_error_boundary() {
    let model = graph(1, 0b0010, true);
    let fallible_reply = Expr::If(
        Box::new(Expr::Read(Read::Current(0))),
        Box::new(Expr::Head(Box::new(Expr::MakeSeq(Sort::Bool, 0, vec![])))),
        Box::new(boolean(false)),
    );
    for (trigger, verdict, row) in [
        (
            0,
            TemporalVerdict::Holds,
            ResponseCoverage {
                no_trigger: 1,
                ..Default::default()
            },
        ),
        (
            1,
            TemporalVerdict::EvaluationError(Diagnostic::EmptyHead),
            ResponseCoverage {
                pending: 1,
                pending_seeds: 1,
                ..Default::default()
            },
        ),
        (
            3,
            TemporalVerdict::EvaluationError(Diagnostic::EmptyHead),
            ResponseCoverage::default(),
        ),
    ] {
        let mut clause = response(trigger, 0);
        clause.response = fallible_reply.clone();
        let query = TemporalQuery {
            responses: vec![clause],
            fairness: vec![],
        };
        let (actual, coverage, work) = observed(&model, &query, false, None);
        assert_eq!(actual, verdict);
        assert_eq!(coverage.exhaustive, verdict == TemporalVerdict::Holds);
        assert_eq!(coverage.responses, [row]);
        if matches!(verdict, TemporalVerdict::EvaluationError(_)) {
            let (cutoff, partial, _) = observed(&model, &query, false, Some(work - 1));
            assert_eq!(cutoff, TemporalVerdict::Cutoff);
            assert_eq!(partial, coverage);
        }
    }
}

#[cfg(feature = "branch-observation-study")]
proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn action_counts_match_the_independent_reachable_edges(
        initial in 1u8..4,
        edges in 0u8..16,
        pinned in any::<bool>(),
    ) {
        let model = graph(initial, edges, true);
        let query = TemporalQuery {
            responses: vec![response(1, 0)],
            fairness: vec![],
        };
        let pins: &[Value] = &[];
        let pin = pinned.then_some(pins);
        let baseline_meter = Meter::new(None);
        let (baseline, _) = model.run_temporal_with_coverage(&query, pin, &baseline_meter);
        let mut reachable = initial;
        if initial & 1 != 0 && edges & 0b0010 != 0 {
            reachable |= 2;
        }
        if initial & 2 != 0 && edges & 0b0100 != 0 {
            reachable |= 1;
        }
        let low = if reachable & 1 != 0 { 0b0011 } else { 0 };
        let high = if reachable & 2 != 0 { 0b1100 } else { 0 };
        let expected = edges & (low | high);
        let named = u64::from(expected.count_ones());
        let changing = u64::from((expected & 0b0110).count_ones());
        let full = baseline.stats.work;
        prop_assert_eq!(full, baseline_meter.work());
        for cap in [0, full - 1, full] {
            let meter = Meter::new(Some(cap)).with_action_activity(1);
            let (report, _) = model.run_temporal_with_coverage(&query, pin, &meter);
            let ordinary_meter = Meter::new(Some(cap));
            let (ordinary, _) = model.run_temporal_with_coverage(&query, pin, &ordinary_meter);
            prop_assert_eq!(&report.verdict, &ordinary.verdict);
            prop_assert_eq!(&report.stats, &ordinary.stats);
            prop_assert_eq!(meter.work(), ordinary_meter.work());
            let counts = meter.action_activity().next().unwrap();
            prop_assert_eq!(counts.named, report.stats.named_edges);
            if cap == full {
                prop_assert_eq!((counts.named, counts.changing), (named, changing));
            } else {
                prop_assert!(counts.named <= named && counts.changing <= changing);
            }
        }
    }
}
