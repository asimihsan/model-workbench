//! Profile production comparator calls with complete and one-short budgets.

use model_workbench::{
    CheckOptions, Diagnostic, Document, Outcome, Stats, TriggerCoverage, compare_fairness,
    encode_trace, prepare, replay,
};
use serde::Serialize;

mod fairness_fixture;
use fairness_fixture::{FAIR_LOCK, PRINT_PROPERTY, print_shop};

#[cfg(feature = "instrumentation")]
#[path = "fairness_fixture/phases.rs"]
mod phases;

const REPEATS: u64 = 2;

struct Batch<'a> {
    document: &'a Document,
    property: &'static str,
    settings: &'a [(&'a str, bool)],
    graph: (u64, u64),
    exact_prefix: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Measurement {
    complete_work: u64,
    one_short_work: u64,
    replay_work: u64,
    replayed: usize,
    cutoff_unstarted: usize,
    prefix_unstarted: usize,
}

#[derive(Debug, PartialEq, Eq)]
struct ProbeSummary(Outcome, Stats, TriggerCoverage);

#[inline(never)]
fn exercise(batch: &Batch<'_>) -> Result<Measurement, Diagnostic> {
    let names: Vec<_> = batch.settings.iter().map(|&(name, _)| name).collect();
    let compare = |work_limit| {
        compare_fairness(
            batch.document,
            batch.property,
            &names,
            None,
            &CheckOptions {
                work_limit,
                ..Default::default()
            },
        )
    };
    let complete = compare(None)?;
    assert!(complete.unstarted.is_empty());
    assert_eq!(complete.probes.len(), batch.settings.len());
    assert_eq!(
        complete.work,
        complete
            .probes
            .iter()
            .map(|probe| probe.check.work)
            .sum::<u64>()
    );
    let mut replay_work = 0;
    let mut replayed = 0;
    let mut expected = Vec::with_capacity(complete.probes.len());
    for (probe, &(name, holds)) in complete.probes.into_iter().zip(batch.settings) {
        let report = probe.check.result?;
        assert_eq!(probe.scenario, name);
        assert_eq!(report.selection.scenario, name);
        assert_eq!(report.stats.work, probe.check.work);
        assert_eq!(
            report.outcome,
            if holds {
                Outcome::Holds
            } else {
                Outcome::Violation
            }
        );
        assert_eq!((report.stats.states, report.stats.named_edges), batch.graph);
        let TriggerCoverage::Observed {
            admissible_instances,
            initialized_instances,
            scans,
        } = &probe.check.trigger_coverage
        else {
            panic!("completed probe has no temporal coverage");
        };
        assert_eq!((*admissible_instances, *initialized_instances), (1, 1));
        assert_eq!(scans.exhaustive, holds);
        assert_eq!(scans.responses.len(), 1);
        let scan = &scans.responses[0];
        if holds {
            assert_eq!(scan.pending, 2);
        } else {
            assert!((1..=2).contains(&scan.pending));
        }
        assert!(scan.pending_seeds >= scan.pending);

        if holds {
            assert!(report.witness.is_none() && report.lasso.is_none());
        } else {
            let trace = encode_trace(&report)?;
            let replayed_report = replay(batch.document, &trace, None)?;
            assert_eq!(replayed_report.selection, report.selection);
            assert_eq!(Some(replayed_report.instance), report.instance);
            assert_eq!(Some(replayed_report.witness), report.witness);
            assert_eq!(replayed_report.lasso, report.lasso);
            replay_work += replayed_report.work;
            replayed += 1;
        }
        expected.push(ProbeSummary(
            report.outcome,
            report.stats,
            probe.check.trigger_coverage,
        ));
    }

    let one_short = compare(Some(complete.work - 1))?;
    assert_eq!(one_short.work, complete.work - 1);
    assert!(one_short.unstarted.is_empty());
    assert_eq!(one_short.probes.len(), expected.len());
    let mut probes = one_short.probes.into_iter();
    let cutoff = probes
        .next_back()
        .expect("one-short attempted its last probe");
    for ((probe, name), expected) in probes.zip(&names).zip(&expected) {
        let report = probe.check.result?;
        assert_eq!(probe.scenario.as_str(), *name);
        assert_eq!(probe.check.work, report.stats.work);
        assert_eq!(
            expected,
            &ProbeSummary(report.outcome, report.stats, probe.check.trigger_coverage)
        );
    }
    let report = cutoff.check.result?;
    assert_eq!(Some(cutoff.scenario.as_str()), names.last().copied());
    assert_eq!(report.outcome, Outcome::Cutoff);
    assert!(report.witness.is_none() && report.lasso.is_none());
    let TriggerCoverage::Observed { scans, .. } = cutoff.check.trigger_coverage else {
        panic!("final cutoff occurred before temporal checking");
    };
    assert!(!scans.exhaustive);

    let mut prefix_unstarted = 0;
    if batch.exact_prefix {
        let prefix = compare(Some(expected[0].1.work))?;
        assert_eq!(prefix.work, expected[0].1.work);
        assert_eq!(prefix.probes.len(), 1);
        assert!(
            prefix
                .unstarted
                .iter()
                .map(String::as_str)
                .eq(names[1..].iter().copied())
        );
        let first = prefix.probes.into_iter().next().unwrap();
        let report = first.check.result?;
        assert_eq!(first.scenario, names[0]);
        assert_eq!(
            expected[0],
            ProbeSummary(report.outcome, report.stats, first.check.trigger_coverage)
        );
        prefix_unstarted = prefix.unstarted.len();
    }

    Ok(Measurement {
        complete_work: complete.work,
        one_short_work: one_short.work,
        replay_work,
        replayed,
        cutoff_unstarted: one_short.unstarted.len(),
        prefix_unstarted,
    })
}

fn main() -> Result<(), Diagnostic> {
    let mut args = std::env::args().skip(1);
    let mode = args.next();
    assert!(args.next().is_none(), "expected at most one argument");
    let lock = prepare(FAIR_LOCK)?;
    let (source, settings) = print_shop();
    let shop = prepare(&source)?;
    let settings: Vec<_> = settings
        .iter()
        .map(|(name, holds)| (name.as_str(), *holds))
        .collect();
    let lock = Batch {
        document: &lock,
        property: "NoStarvation",
        settings: &[("Weak", false), ("Strong", true)],
        graph: (8, 14),
        exact_prefix: true,
    };
    let shop = Batch {
        document: &shop,
        property: PRINT_PROPERTY,
        settings: &settings,
        graph: (72, 148),
        exact_prefix: false,
    };

    if let Some(argument) = mode {
        #[cfg(feature = "instrumentation")]
        if argument == "--phases" {
            phases::run("fair-lock", || exercise(&lock))?;
            phases::run("print-shop", || exercise(&shop))?;
            return Ok(());
        }
        panic!("unsupported fairness profile argument: {argument}");
    }

    let first = (exercise(&lock)?, exercise(&shop)?);
    assert_eq!((first.0.replayed, first.1.replayed), (1, 18));
    for _ in 1..REPEATS {
        assert_eq!((exercise(&lock)?, exercise(&shop)?), first);
    }
    println!(
        concat!(
            "{{\"workload\":\"fairness-comparison-v1\",\"repeats\":{},",
            "\"fair_lock_probes\":{},\"fair_lock_replays\":{},\"fair_lock_unstarted\":{},",
            "\"print_shop_probes\":{},\"print_shop_replays\":{},\"full_and_one_short\":true}}"
        ),
        REPEATS,
        lock.settings.len(),
        first.0.replayed,
        first.0.prefix_unstarted,
        shop.settings.len(),
        first.1.replayed,
    );
    Ok(())
}
