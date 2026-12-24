//! Quint/Lamport one-transaction consistency model against a direct-state oracle.
#[path = "fixtures/teaching_graph.rs"]
mod oracle;
use model_workbench::{Outcome, check, encode_trace, prepare, replay};
use oracle::{Edge, edge};
const MODEL: &str = include_str!("../../../examples/two-phase-commit/two_phase_commit.model");

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Transaction {
    rms: Vec<u8>,
    tm: u8,
    sent: u8,
    received: u8,
    commit: bool,
    abort: bool,
}
fn initial(n: usize) -> Transaction {
    Transaction {
        rms: vec![0; n],
        tm: 0,
        sent: 0,
        received: 0,
        commit: false,
        abort: false,
    }
}
fn changed(s: &Transaction, r: usize, value: u8) -> Transaction {
    let mut next = s.clone();
    next.rms[r] = value;
    next
}
fn successors(s: &Transaction, broken: bool) -> Vec<Edge<Transaction>> {
    let mut edges = Vec::new();
    for r in 0..s.rms.len() {
        let bit = 1 << r;
        let arg = [u8::try_from(r).unwrap()];
        if s.rms[r] == 0 {
            let mut next = changed(s, r, 1);
            next.sent |= bit;
            edges.push(edge("prepare", &arg, next));
        }
        if s.tm == 0 && s.sent & bit != 0 {
            let mut next = s.clone();
            next.received |= bit;
            edges.push(edge("receivePrepared", &arg, next));
        }
        if s.rms[r] == 0 || s.abort {
            edges.push(edge("abort", &arg, changed(s, r, 3)));
        }
        if s.commit {
            edges.push(edge("commit", &arg, changed(s, r, 2)));
        }
        if broken && s.rms[r] == 1 {
            edges.push(edge("timeout", &arg, changed(s, r, 3)));
        }
    }
    if s.tm == 0 {
        let mut next = s.clone();
        next.tm = 2;
        next.abort = true;
        edges.push(edge("decideAbort", &[], next));
        if usize::from(s.received) == (1 << s.rms.len()) - 1 {
            let mut next = s.clone();
            next.tm = 1;
            next.commit = true;
            edges.push(edge("decideCommit", &[], next));
        }
    }
    edges
}
fn decode(state: &model_workbench::State, rms: &[&str]) -> Transaction {
    Transaction {
        rms: oracle::map(
            oracle::value(state, "state"),
            rms,
            &["Working", "Prepared", "Committed", "Aborted"],
        ),
        tm: oracle::ordinal(
            oracle::value(state, "tm"),
            &["Init", "TMCommitted", "TMAborted"],
        ),
        sent: oracle::mask(oracle::value(state, "preparedMessages"), rms),
        received: oracle::mask(oracle::value(state, "receivedPrepared"), rms),
        commit: oracle::boolean(state, "commitMessage"),
        abort: oracle::boolean(state, "abortMessage"),
    }
}
fn violates(s: &Transaction) -> bool {
    s.rms.contains(&2) && s.rms.contains(&3)
}
fn exercise(n: usize, limit: Option<u64>) {
    let source = MODEL.replace("exactly 2", &format!("exactly {n}"));
    let names: Vec<_> = (0..n).map(|r| format!("@RM#{r}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let doc = prepare(&source).unwrap();
    for (scenario, broken) in [("Safe", false), ("Broken", true)] {
        let (states, edges) = oracle::graph(initial(n), |s| successors(s, broken));
        let report = check(&doc, scenario, "Defined", limit).unwrap();
        assert_eq!(report.outcome, Outcome::Holds);
        assert_eq!(
            (report.stats.states, report.stats.named_edges),
            (states.len() as u64, edges)
        );
        let report = check(&doc, scenario, "Consistent", limit).unwrap();
        let first = states
            .iter()
            .filter(|(s, _)| violates(s))
            .map(|(_, d)| *d)
            .min();
        if let Some(distance) = first {
            assert_eq!(report.outcome, Outcome::Violation);
            let witness = report.witness.as_ref().unwrap();
            assert_eq!(witness.steps.len(), distance);
            let end = oracle::validate(
                witness,
                initial(n),
                |s| decode(s, &names),
                |v| oracle::ordinal(v, &names),
                |s| successors(s, broken),
            );
            assert!(violates(&end));
            assert_eq!(
                replay(&doc, &encode_trace(&report).unwrap(), limit)
                    .unwrap()
                    .witness,
                *witness
            );
        } else {
            assert_eq!(report.outcome, Outcome::Holds);
        }
        let factored = check(&doc, scenario, "Factored", limit).unwrap();
        assert_eq!(factored.outcome, report.outcome);
        assert_eq!(
            (factored.stats.states, factored.stats.named_edges),
            (report.stats.states, report.stats.named_edges)
        );
        eprintln!(
            "2pc participants={n} {scenario} states={} edges={edges} shortest_failure={first:?}",
            states.len()
        );
    }
}
#[test]
fn bounded_consistency_and_broken_timeouts_match_independent_oracle() {
    assert!(MODEL.len() <= model_workbench::SOURCE_BYTE_LIMIT);
    for n in 2..=4 {
        exercise(n, None);
    }
}
#[test]
#[ignore = "release five-participant 2PC acceptance"]
fn five_participants_match_full_oracle_with_explicit_budget() {
    exercise(5, Some(50_000_000));
}
#[test]
fn successful_commit_is_reachable_and_replays() {
    let doc = prepare(MODEL).unwrap();
    let report = check(&doc, "Safe", "AllCommitted", None).unwrap();
    assert_eq!(report.outcome, Outcome::Found);
    let witness = report.witness.as_ref().unwrap();
    let names = ["@RM#0", "@RM#1"];
    let end = oracle::validate(
        witness,
        initial(2),
        |s| decode(s, &names),
        |v| oracle::ordinal(v, &names),
        |s| successors(s, false),
    );
    assert!(end.rms.iter().all(|s| *s == 2));
    assert_eq!(
        replay(&doc, &encode_trace(&report).unwrap(), None)
            .unwrap()
            .witness,
        *witness
    );
}
