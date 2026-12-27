//! Quint/Lamport one-transaction consistency model against a direct-state oracle.
#[path = "fixtures/teaching_graph.rs"]
mod oracle;
use model_workbench::{Outcome, check, encode_trace, prepare, replay};
use oracle::{Edge, edge};
use proptest::prelude::*;
use std::collections::{BTreeMap, btree_map::Entry};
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
type Participant = (u8, bool, bool);

fn row(state: &Transaction, r: usize) -> Participant {
    let bit = 1 << r;
    (
        state.rms[r],
        state.sent & bit != 0,
        state.received & bit != 0,
    )
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Orbit {
    rows: Vec<Participant>,
    tm: u8,
    commit: bool,
    abort: bool,
}

fn key(state: &Transaction) -> Orbit {
    let mut rows: Vec<_> = (0..state.rms.len()).map(|r| row(state, r)).collect();
    rows.sort_unstable();
    Orbit {
        rows,
        tm: state.tm,
        commit: state.commit,
        abort: state.abort,
    }
}

fn shadow<S: Ord, K: Clone + Ord, A: Ord>(
    states: &BTreeMap<S, usize>,
    key: impl Fn(&S) -> K,
    successors: impl Fn(&S) -> Vec<Edge<S>>,
    argument: impl Fn(&S, u8) -> A,
    violates: impl Fn(&S) -> bool,
) -> (usize, u64, Option<usize>) {
    let mut classes = BTreeMap::new();
    let mut named_edges = 0;
    for (state, depth) in states {
        let mut outgoing = successors(state)
            .into_iter()
            .map(|edge| {
                assert!(states.contains_key(&edge.target));
                let arguments: Vec<_> = edge
                    .arguments
                    .into_iter()
                    .map(|index| argument(state, index))
                    .collect();
                (edge.action, arguments, key(&edge.target))
            })
            .collect::<Vec<_>>();
        // Preserve multiplicity, including named self-loops. Anonymous
        // arguments denote the participant's whole source row.
        outgoing.sort_unstable();
        named_edges += u64::try_from(outgoing.len()).unwrap();
        let bad = violates(state);
        match classes.entry(key(state)) {
            Entry::Vacant(entry) => {
                entry.insert((*depth, bad, outgoing));
            }
            Entry::Occupied(mut entry) => {
                let (first, member_bad, expected) = entry.get_mut();
                assert_eq!(bad, *member_bad);
                assert!(
                    &outgoing == expected,
                    "orbit changes the named outgoing multiset"
                );
                *first = (*first).min(*depth);
            }
        }
    }
    let shortest = classes
        .values()
        .filter(|(_, bad, _)| *bad)
        .map(|(depth, _, _)| *depth)
        .min();
    (classes.len(), named_edges, shortest)
}

fn matches_permutation(left: &Transaction, right: &Transaction) -> bool {
    fn visit(left: &Transaction, right: &Transaction, at: usize, taken: u8) -> bool {
        at == left.rms.len()
            || (0..right.rms.len()).any(|target| {
                let bit = 1 << target;
                taken & bit == 0
                    && left.rms[at] == right.rms[target]
                    && ((left.sent >> at) & 1) == ((right.sent >> target) & 1)
                    && ((left.received >> at) & 1) == ((right.received >> target) & 1)
                    && visit(left, right, at + 1, taken | bit)
            })
    }
    left.rms.len() == right.rms.len()
        && left.tm == right.tm
        && left.commit == right.commit
        && left.abort == right.abort
        && visit(left, right, 0, 0)
}

fn permute(state: &Transaction, order: &[usize]) -> Transaction {
    let mut next = initial(order.len());
    next.tm = state.tm;
    next.commit = state.commit;
    next.abort = state.abort;
    for (at, &from) in order.iter().enumerate() {
        let (status, sent, received) = row(state, from);
        next.rms[at] = status;
        next.sent |= u8::from(sent) << at;
        next.received |= u8::from(received) << at;
    }
    next
}

proptest! {
    #[test]
    fn joint_row_keys_match_brute_force_bijections(
        left in prop::collection::vec(0u8..4, 2..=4),
        right in prop::collection::vec(0u8..4, 2..=4),
        bits in any::<[u8; 6]>(),
        ranking in any::<[u8; 4]>(),
        flags in any::<[bool; 4]>(),
    ) {
        let a = Transaction { rms: left, tm: bits[0] % 3, sent: bits[2], received: bits[3], commit: flags[0], abort: flags[1] };
        let b = Transaction { rms: right, tm: bits[1] % 3, sent: bits[4], received: bits[5], commit: flags[2], abort: flags[3] };
        let mut order: Vec<_> = (0..a.rms.len()).collect();
        order.sort_by_key(|&i| (ranking[i], i));
        let permuted = permute(&a, &order);
        prop_assert!(matches_permutation(&a, &permuted));
        prop_assert_eq!(key(&a), key(&permuted));
        prop_assert_eq!(key(&a) == key(&b), matches_permutation(&a, &b));
    }
}

#[test]
fn equal_column_counts_do_not_merge_different_joint_rows_or_globals() {
    let state = Transaction {
        rms: vec![0, 1],
        tm: 0,
        sent: 1,
        received: 1,
        commit: false,
        abort: false,
    };
    let mut changed = state.clone();
    changed.sent = 2;
    assert_ne!(key(&state), key(&changed));
    changed.sent = 1;
    changed.commit = true;
    assert_ne!(key(&state), key(&changed));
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
        let (orbits, named, shortest) = shadow(
            &states,
            key,
            |s| successors(s, broken),
            |s, r| row(s, usize::from(r)),
            violates,
        );
        assert_eq!(named, edges);
        match (n, broken) {
            (2, false) => assert_eq!((states.len(), orbits), (56, 34)),
            (4, false) => assert_eq!((states.len(), orbits), (1_568, 166)),
            (4, true) => assert_eq!((states.len(), orbits, shortest), (2_673, 267, Some(11))),
            _ => {}
        }
        let report = check(&doc, scenario, "Consistent", limit).unwrap();
        let first = states
            .iter()
            .filter(|(s, _)| violates(s))
            .map(|(_, d)| *d)
            .min();
        assert_eq!(shortest, first);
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
            "2pc participants={n} {scenario} states={} orbits={orbits} edges={edges} shortest_failure={first:?}",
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
    // The TLC reachability checks independently measured these lengths.
    for (n, distance) in [(2, 7), (3, 10), (4, 13)] {
        let source = MODEL.replace("exactly 2", &format!("exactly {n}"));
        let names: Vec<_> = (0..n).map(|r| format!("@RM#{r}")).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let doc = prepare(&source).unwrap();
        let report = check(&doc, "Safe", "AllCommitted", None).unwrap();
        assert_eq!(report.outcome, Outcome::Found, "{n} managers");
        let witness = report.witness.as_ref().unwrap();
        assert_eq!(witness.steps.len(), distance, "{n} managers");
        let end = oracle::validate(
            witness,
            initial(n),
            |s| decode(s, &names),
            |v| oracle::ordinal(v, &names),
            |s| successors(s, false),
        );
        assert_eq!(end.rms, vec![2; n]);
        assert_eq!(
            replay(&doc, &encode_trace(&report).unwrap(), None)
                .unwrap()
                .witness,
            *witness
        );
    }
}

#[test]
fn fair_lock_names_preserve_labels_and_anonymous_rows_form_orbits() {
    const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
    let successors = |state: &[u8; 2]| {
        let mut outgoing = Vec::new();
        for client in 0..state.len() {
            let (action, phase) = match state[client] {
                0 => ("request", 1),
                1 if !state.contains(&2) => ("acquire", 2),
                2 => ("release", 0),
                _ => continue,
            };
            let mut target = *state;
            target[client] = phase;
            outgoing.push(edge(action, &[u8::try_from(client).unwrap()], target));
        }
        outgoing
    };
    let (states, edges) = oracle::graph([0; 2], successors);
    assert_eq!((states.len(), edges), (8, 14));
    for anonymous in [false, true] {
        let source = if anonymous {
            LOCK.replace("{alice, bob}", "exactly 2")
        } else {
            LOCK.to_owned()
        };
        let report = check(&prepare(&source).unwrap(), "Weak", "MutualExclusion", None).unwrap();
        assert_eq!(report.outcome, Outcome::Holds);
        assert_eq!((report.stats.states, report.stats.named_edges), (8, 14));
        let (classes, named, shortest) = shadow(
            &states,
            |state| {
                let mut result = *state;
                if anonymous {
                    result.sort_unstable();
                }
                result
            },
            successors,
            |state, index| {
                if anonymous {
                    state[usize::from(index)]
                } else {
                    index
                }
            },
            |state| *state == [2, 2],
        );
        assert_eq!(
            (classes, named, shortest),
            (if anonymous { 5 } else { 8 }, 14, None)
        );
    }
}

#[test]
#[ignore = "private W18 participant orbit profile"]
fn six_participant_shadow_profile() {
    let mode = std::env::var("WORKBENCH_W18_MODE").unwrap();
    let budget = 50_000_000;
    let mut work = None;
    let mut orbits = None;
    let (states, edges, outcome) = if mode == "engine" {
        let source = MODEL.replace("exactly 2", "exactly 6");
        let report = check(
            &prepare(&source).unwrap(),
            "Safe",
            "Consistent",
            Some(budget),
        )
        .unwrap();
        assert!(report.stats.work <= budget);
        work = Some(report.stats.work);
        match report.outcome {
            Outcome::Holds => {
                assert_eq!(report.stats.states, 50_816);
                (report.stats.states, report.stats.named_edges, "holds")
            }
            Outcome::Cutoff => (report.stats.states, report.stats.named_edges, "cutoff"),
            unexpected => panic!("unexpected Safe result: {unexpected:?}"),
        }
    } else {
        let (labeled, edges) = oracle::graph(initial(6), |state| successors(state, false));
        assert_eq!(labeled.len(), 50_816);
        if mode == "shadow" {
            let (count, named, shortest) = shadow(
                &labeled,
                key,
                |s| successors(s, false),
                |s, r| row(s, usize::from(r)),
                violates,
            );
            assert_eq!((count, named, shortest), (553, edges, None));
            orbits = Some(count);
        } else {
            assert_eq!(mode, "oracle");
            assert!(!labeled.keys().any(violates));
        }
        (labeled.len() as u64, edges, "holds")
    };
    let receipt = serde_json::json!({
        "mode": mode,
        "participants": 6,
        "work_cap": (mode == "engine").then_some(budget),
        "work": work,
        "states": states,
        "named_edges": edges,
        "orbits": orbits,
        "outcome": outcome,
    });
    println!("W18_SHADOW {receipt}");
}

#[cfg(feature = "safety-orbit-study")]
mod safety_orbits {
    use super::*;
    use model_workbench::{Coverage, DiagnosticKind, check_safety_orbits};

    #[test]
    fn representatives_preserve_outcomes_and_concrete_shortest_violation() {
        for n in 2..=4 {
            let source = MODEL.replace("exactly 2", &format!("exactly {n}"));
            let doc = prepare(&source).unwrap();
            for (scenario, broken) in [("Safe", false), ("Broken", true)] {
                let (states, _) = oracle::graph(initial(n), |s| successors(s, broken));
                let expected_orbits: std::collections::BTreeSet<_> =
                    states.keys().map(key).collect();
                let full = check_safety_orbits(&doc, scenario, "Defined", "RM", None).unwrap();
                assert_eq!(full.coverage, Coverage::Representatives);
                assert_eq!(full.outcome, Outcome::Holds);
                assert_eq!(full.stats.states, expected_orbits.len() as u64);

                let report = check_safety_orbits(&doc, scenario, "Consistent", "RM", None).unwrap();
                let ordinary = check(&doc, scenario, "Consistent", None).unwrap();
                assert_eq!(report.outcome, ordinary.outcome);
                let shortest = states
                    .iter()
                    .filter(|(s, _)| violates(s))
                    .map(|(_, d)| *d)
                    .min();
                assert_eq!(
                    report.witness.as_ref().map(|witness| witness.steps.len()),
                    shortest
                );
                if let Some(witness) = &report.witness {
                    assert_eq!(
                        replay(&doc, &encode_trace(&report).unwrap(), None)
                            .unwrap()
                            .witness,
                        *witness
                    );
                }
            }
        }
    }

    #[test]
    fn cutoffs_are_explicit_before_certification_and_during_traversal() {
        let doc = prepare(MODEL).unwrap();
        let whole = check_safety_orbits(&doc, "Safe", "Defined", "RM", None).unwrap();
        for limit in [0, whole.stats.work / 2, whole.stats.work - 1] {
            let partial = check_safety_orbits(&doc, "Safe", "Defined", "RM", Some(limit)).unwrap();
            assert_eq!(partial.outcome, Outcome::Cutoff);
            assert!(partial.stats.work <= limit);
            assert!(partial.witness.is_none());
        }
        let exact =
            check_safety_orbits(&doc, "Safe", "Defined", "RM", Some(whole.stats.work)).unwrap();
        assert_eq!(exact.stats, whole.stats);
        assert_eq!(exact.outcome, Outcome::Holds);
    }

    #[test]
    fn named_non_invariant_and_unfixed_queries_are_rejected() {
        let named = prepare(&MODEL.replace("exactly 2", "{first, second}")).unwrap();
        assert_eq!(
            check_safety_orbits(&named, "Safe", "Consistent", "RM", None)
                .unwrap_err()
                .kind,
            DiagnosticKind::Unsupported
        );
        let fixed = prepare(MODEL).unwrap();
        assert_eq!(
            check_safety_orbits(&fixed, "Safe", "AllCommitted", "RM", None)
                .unwrap_err()
                .kind,
            DiagnosticKind::Unsupported
        );
        let unfixed = prepare(&MODEL.replace(" bind unsafeTimeout = false", "")).unwrap();
        assert_eq!(
            check_safety_orbits(&unfixed, "Safe", "Consistent", "RM", None)
                .unwrap_err()
                .kind,
            DiagnosticKind::Unsupported
        );
    }

    #[test]
    fn rejects_oversized_intermediates_even_when_one_permutation_skips_them() {
        let source = r#"
model Oversized {
  sig P
  sig Big
  var s: Set<P>
  init { (any p in P: p in s) and (any p in P: not (p in s)) }
  invariant Checked =
    any p in P: (p in s) or (
      (map i in Big: (map j in Big: (map k in Big: true))) ==
      (map i in Big: (map j in Big: (map k in Big: true)))
    )
  scenario S { scope P = exactly 2 scope Big = exactly 16 }
  check Checked in S
}
"#;
        let doc = prepare(source).unwrap();
        let labeled = check(&doc, "S", "Checked", Some(1_000_000)).unwrap_err();
        assert_eq!(labeled.kind, DiagnosticKind::Cutoff);
        assert!(
            labeled.message.contains("MaterializationLimit"),
            "{labeled:?}"
        );
        let orbit = check_safety_orbits(&doc, "S", "Checked", "P", None).unwrap_err();
        assert_eq!(orbit.kind, DiagnosticKind::Unsupported);
    }

    #[test]
    fn anonymous_fair_lock_safety_also_preserves_the_invariant() {
        let source = include_str!("../../../examples/fair-lock/fair_lock.model")
            .replace("{alice, bob}", "exactly 4");
        let doc = prepare(&source).unwrap();
        let labeled = check(&doc, "Weak", "MutualExclusion", None).unwrap();
        let reduced = check_safety_orbits(&doc, "Weak", "MutualExclusion", "Client", None).unwrap();
        assert_eq!(labeled.outcome, Outcome::Holds);
        assert_eq!(labeled.outcome, reduced.outcome);
        assert_eq!((labeled.stats.states, reduced.stats.states), (48, 9));
    }

    #[test]
    #[ignore = "dedicated native safety-orbit paired profile"]
    fn native_safety_orbit_profile() {
        let mode = std::env::var("WORKBENCH_W18_MODE").unwrap();
        let source = MODEL.replace("exactly 2", "exactly 4");
        let repeats = 8;
        let mut last = None;
        for _ in 0..repeats {
            let doc = prepare(&source).unwrap();
            let report = match mode.as_str() {
                "labeled" => check(&doc, "Safe", "Consistent", None).unwrap(),
                "reduced" => check_safety_orbits(&doc, "Safe", "Consistent", "RM", None).unwrap(),
                _ => panic!("unexpected safety profile arm"),
            };
            assert_eq!(report.outcome, Outcome::Holds);
            assert_eq!(
                report.stats.states,
                if mode == "labeled" { 1568 } else { 166 }
            );
            if let Some(previous) = last {
                assert_eq!(previous, report.stats);
            }
            last = Some(report.stats);
        }
        let stats = last.unwrap();
        println!(
            "W18_QUOTIENT {}",
            serde_json::json!({
                "mode": mode, "participants": 4, "repeats": repeats,
                "outcome": "holds", "states": stats.states, "named_edges": stats.named_edges,
                "work": stats.work, "structural_work": stats.structural_work,
                "transition_work": stats.transition_work,
            })
        );
    }
}
