//! Independent bit-mask oracle for the actual generated named quorum designs.
use super::*;
use crate::prepare;
use std::collections::BTreeSet;
use std::ops::ControlFlow;

const SOURCE: &str = include_str!("../../../../examples/flexible-paxos/quorums.model");
const LIMIT: u64 = 500_000_000;

fn rows(mask: u16) -> [u16; 4] {
    [mask & 15, (mask >> 4) & 15, (mask >> 8) & 15, mask >> 12]
}
fn admitted(mask: u16) -> bool {
    let [a, b, c, d] = rows(mask);
    [a, b, c, d].into_iter().all(|row| row != 0) && a != b && c != d
}
fn cross_phase(mask: u16) -> bool {
    let [a, b, c, d] = rows(mask);
    [a & c, a & d, b & c, b & d].into_iter().all(|row| row != 0)
}
fn available(mask: u16) -> bool {
    let [a, b, c, d] = rows(mask);
    (0..4).all(|failed| {
        let bit = 1 << failed;
        (a & bit == 0 || b & bit == 0) && (c & bit == 0 || d & bit == 0)
    })
}
fn mask(values: &[core::Value]) -> u16 {
    let core::ValueRef::Set(edges) = values[0].kind() else {
        panic!("relation")
    };
    edges.iter().fold(0, |mask, edge| {
        let core::ValueRef::Record(endpoints) = edge.kind() else {
            panic!("tuple")
        };
        let [left, right] = endpoints.as_slice() else {
            panic!("edge")
        };
        let (core::ValueRef::Atom(_, quorum), core::ValueRef::Atom(_, acceptor)) =
            (left.kind(), right.kind())
        else {
            panic!("edge")
        };
        mask | (1 << (4 * quorum + acceptor))
    })
}

fn generated(scenario: &str, property: &str) -> (BTreeSet<u16>, BTreeSet<u16>) {
    let document = prepare(SOURCE).unwrap();
    let selected = elaborate(document.tree.root(), scenario, property).unwrap();
    let SelectedQuery::Structural {
        model, predicate, ..
    } = selected.plan
    else {
        panic!("structural query")
    };
    let meter = core::Meter::new(Some(LIMIT));
    let mut all = BTreeSet::new();
    let mut matching = BTreeSet::new();
    let end = model
        .visit_admissible(&meter, |values| {
            let value = mask(values);
            assert!(all.insert(value), "duplicate named design {value:04x}");
            match model.run_pinned(&predicate, values, &meter).verdict {
                core::StaticVerdict::Found(_) => {
                    matching.insert(value);
                }
                core::StaticVerdict::Unreachable => {}
                other => panic!("admitted design failed {value:04x}: {other:?}"),
            }
            Ok(ControlFlow::<()>::Continue(()))
        })
        .unwrap();
    assert!(matches!(end, ControlFlow::Continue(())));
    eprintln!(
        "quorums scenario={scenario} property={property} designs={} matches={} work={}",
        all.len(),
        matching.len(),
        meter.work()
    );
    (all, matching)
}

#[test]
#[ignore = "release exhaustive quorum acceptance"]
fn all_named_quorum_designs_match_independent_bitset_oracle() {
    let raw: Vec<_> = (0..=u16::MAX).collect();
    assert_eq!(raw.len(), 65_536);
    let permissive: BTreeSet<_> = raw.iter().copied().filter(|mask| admitted(*mask)).collect();
    let safe: BTreeSet<_> = permissive
        .iter()
        .copied()
        .filter(|mask| cross_phase(*mask))
        .collect();
    let robust: BTreeSet<_> = safe
        .iter()
        .copied()
        .filter(|mask| available(*mask))
        .collect();
    assert_eq!(
        (permissive.len(), safe.len(), robust.len()),
        (44_100, 17_648, 24)
    );
    let (actual, bad) = generated("Permissive", "BadCrossPhase");
    assert_eq!(actual, permissive);
    assert_eq!(bad, permissive.difference(&safe).copied().collect());
    let (actual, actual_robust) = generated("Safe", "SingleFailureAvailable");
    assert_eq!(actual, safe);
    assert_eq!(actual_robust, robust);
}
