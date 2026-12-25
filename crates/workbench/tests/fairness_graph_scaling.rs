use model_workbench::{
    CheckOptions, Document, Outcome, TriggerCoverage, check_with_trigger_coverage,
    compare_fairness, encode_trace, prepare, replay,
};
use proptest::prelude::*;

const FAIR_LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
const PROPERTY: &str = "NoStarvation";

fn model(clients: u8) -> Document {
    let names: Vec<_> = (0..clients)
        .map(|client| format!("client{client}"))
        .collect();
    prepare(&FAIR_LOCK.replace("alice, bob", &names.join(", "))).unwrap()
}

fn dimensions(clients: u8) -> (u64, u64) {
    // With the lock free, all clients are Idle or Waiting and each has one move.
    // With one holder, it can release and any other Idle client can request.
    let clients = u64::from(clients);
    let free_count = 1 << clients;
    let held_count = clients * (free_count / 2);
    let held_edges = held_count * (clients + 1) / 2;
    (free_count + held_count, clients * free_count + held_edges)
}

fn options(work: u64) -> CheckOptions {
    CheckOptions {
        work_limit: Some(work),
        ..Default::default()
    }
}

fn graph_budget(document: &Document, scenario: &str, target: u64, full_work: u64) -> u64 {
    let mut lo = 0;
    let mut hi = full_work;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let checked =
            check_with_trigger_coverage(document, scenario, PROPERTY, None, &options(mid));
        if checked.result.unwrap().stats.states >= target {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn graph_construction_cutoff_preserves_the_partial_report_and_unstarted_suffix(
        clients in 2u8..4,
        fraction in 0u64..16,
    ) {
        let document = model(clients);
        let (state_count, _) = dimensions(clients);
        let target = 2 + fraction % (state_count - 2);
        let full = check_with_trigger_coverage(&document, "Weak", PROPERTY, None, &options(100_000_000));
        let weak = full.result.unwrap();
        prop_assert_eq!(weak.stats.states, state_count);

        // Find the first allowance that discovers the target state in the
        // ordinary check's deterministic prefix.
        let lo = graph_budget(&document, "Weak", target, full.work);
        let expected = check_with_trigger_coverage(&document, "Weak", PROPERTY, None, &options(lo));
        let ordinary = expected.result.unwrap();
        prop_assert_eq!(ordinary.outcome, Outcome::Cutoff);
        prop_assert_eq!(ordinary.stats.states, target);
        prop_assert!(ordinary.stats.named_edges > 0);
        prop_assert!(ordinary.witness.is_none() && ordinary.lasso.is_none());
        prop_assert!(
            matches!(
                &expected.trigger_coverage,
                TriggerCoverage::Observed { scans, .. }
                    if !scans.exhaustive
                        && scans.responses.len() == 1
                        && scans.responses[0] == Default::default()
            ),
            "graph construction should stop before any response scan"
        );

        let compared = compare_fairness(&document, PROPERTY, &["Weak", "Strong"], None, &options(lo)).unwrap();
        prop_assert_eq!(compared.probes.len(), 1);
        prop_assert_eq!(compared.unstarted, ["Strong"]);
        prop_assert_eq!(compared.work, lo);
        let probe = &compared.probes[0];
        let actual = probe.check.result.as_ref().unwrap();
        prop_assert_eq!(actual.outcome, ordinary.outcome);
        prop_assert_eq!(actual.stats, ordinary.stats);
        prop_assert_eq!(&actual.selection, &ordinary.selection);
        prop_assert_eq!(&actual.witness, &ordinary.witness);
        prop_assert_eq!(&actual.lasso, &ordinary.lasso);
        prop_assert_eq!(&probe.check.trigger_coverage, &expected.trigger_coverage);

        let strong = check_with_trigger_coverage(&document, "Strong", PROPERTY, None, &options(100_000_000));
        prop_assert_eq!(strong.result.unwrap().outcome, Outcome::Holds);
        let cap = graph_budget(&document, "Strong", target, strong.work);
        let expected = check_with_trigger_coverage(&document, "Strong", PROPERTY, None, &options(cap));
        let cutoff = expected.result.unwrap();
        prop_assert_eq!(cutoff.outcome, Outcome::Cutoff);
        prop_assert_eq!(cutoff.stats.states, target);
        let compared = compare_fairness(
            &document, PROPERTY, &["Weak", "Strong", "Weak"], None, &options(full.work + cap),
        ).unwrap();
        prop_assert_eq!(compared.probes.len(), 2);
        prop_assert_eq!(compared.unstarted, ["Weak"]);
        prop_assert_eq!(compared.work, full.work + cap);
        let passed = compared.probes[0].check.result.as_ref().unwrap();
        prop_assert_eq!(passed.stats, weak.stats);
        prop_assert_eq!(encode_trace(passed).unwrap(), encode_trace(&weak).unwrap());
        let stopped = &compared.probes[1].check;
        let actual = stopped.result.as_ref().unwrap();
        prop_assert_eq!(actual.outcome, cutoff.outcome);
        prop_assert_eq!(actual.stats, cutoff.stats);
        prop_assert_eq!(&actual.selection, &cutoff.selection);
        prop_assert_eq!(&actual.witness, &cutoff.witness);
        prop_assert_eq!(&actual.lasso, &cutoff.lasso);
        prop_assert_eq!(&stopped.trigger_coverage, &expected.trigger_coverage);
    }
}

#[test]
fn six_clients_preserve_graph_size_and_distinguish_weak_and_strong_fairness() {
    let document = model(6);
    let compared = compare_fairness(
        &document,
        PROPERTY,
        &["Weak", "Strong"],
        None,
        &options(100_000_000),
    )
    .unwrap();
    assert!(compared.unstarted.is_empty());
    assert_eq!(compared.probes.len(), 2);
    assert_eq!(dimensions(6), (256, 1056));
    for (probe, outcome) in compared
        .probes
        .into_iter()
        .zip([Outcome::Violation, Outcome::Holds])
    {
        let report = probe.check.result.unwrap();
        assert_eq!(report.outcome, outcome);
        assert_eq!(
            (report.stats.states, report.stats.named_edges),
            dimensions(6)
        );
        let TriggerCoverage::Observed { scans, .. } = probe.check.trigger_coverage else {
            panic!("expected trigger coverage on a complete graph");
        };
        let pending = if outcome == Outcome::Holds { 6 } else { 1 };
        // Each client waits in 32 free states and 5 * 16 held states.
        assert_eq!(scans.responses.len(), 1);
        assert_eq!(scans.responses[0].pending, pending);
        assert_eq!(scans.responses[0].pending_seeds, pending * 112);
        assert_eq!(scans.responses[0].no_trigger, 0);
        assert_eq!(scans.responses[0].immediate, 0);
        if outcome == Outcome::Violation {
            let trace = encode_trace(&report).unwrap();
            let replayed = replay(&document, &trace, None).unwrap();
            assert_eq!(replayed.selection, report.selection);
            assert_eq!(Some(replayed.witness), report.witness);
            assert_eq!(replayed.lasso, report.lasso);
        }
    }
}
