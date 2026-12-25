//! Differential properties include complete cutoff prefixes for small graphs.
use super::{Diagnostic, FairnessKind, GroundAction, GroundFairness, Meter};
use super::{
    graph::{FairEvidence, Graph, Link},
    rows::Rows,
    scc::fair_component_with_storage,
};
use crate::StorageMode;
use proptest::prelude::*;
use std::collections::BTreeSet;

type Outcome = Result<Option<(Vec<usize>, Vec<(usize, Option<usize>)>)>, Diagnostic>;
fn run(
    edges: &[(usize, usize, usize)],
    size: usize,
    strong: bool,
    mode: StorageMode,
    cap: Option<u64>,
) -> (Outcome, u64) {
    let meter = Meter::new(cap);
    let result = (|| {
        let mut outgoing = Rows::new(mode);
        let mut counts = vec![0; size];
        for source in 0..size {
            let mut row = Vec::new();
            for &(from, target, action) in edges {
                if from == source {
                    row.push(Link {
                        target: super::ids::StateId::checked(target, size).unwrap(),
                        label: Some(
                            GroundAction {
                                action,
                                bindings: vec![],
                            }
                            .into(),
                        ),
                    });
                    counts[target] += 1;
                }
            }
            row.push(Link {
                target: super::ids::StateId::checked(source, size).unwrap(),
                label: None,
            });
            counts[source] += 1;
            outgoing.push(row);
        }
        let incoming = Rows::incoming(&outgoing, counts, &meter, mode)?;
        let graph = Graph { outgoing, incoming };
        let fairness: Vec<_> = (0..3)
            .map(|action| GroundFairness {
                kind: if strong {
                    FairnessKind::Strong
                } else {
                    FairnessKind::Weak
                },
                key: GroundAction {
                    action,
                    bindings: vec![],
                },
            })
            .collect();
        let evidence = FairEvidence::build(&graph, &fairness, &meter)?;
        let found = fair_component_with_storage(
            &graph,
            &evidence,
            &BTreeSet::from_iter(0..size),
            &meter,
            mode,
        )?;
        Ok(found.map(|part| (part.members.iter().copied().collect(), part.waypoints)))
    })();
    (result, meter.work())
}
proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn storage_preserves_component_waypoints_work_and_every_small_cutoff(
        size in 1usize..6, raw in prop::collection::vec((0usize..6, 0usize..6, 0usize..3), 0..14), strong in any::<bool>()
    ) {
        let edges: Vec<_> = raw.into_iter().filter(|(from,to,_)| *from < size && *to < size).collect();
        let generic = run(&edges, size, strong, StorageMode::Generic, None);
        let auto = run(&edges, size, strong, StorageMode::Auto, None);
        prop_assert_eq!(&auto, &generic);
        prop_assert!(generic.1 <= 1000);
        for cap in 0..=generic.1 {
            prop_assert_eq!(run(&edges, size, strong, StorageMode::Auto, Some(cap)), run(&edges, size, strong, StorageMode::Generic, Some(cap)));
        }
    }
}

#[test]
fn many_small_components_reuse_one_graph_sized_mark_table() {
    // Every pair is an independent SCC. A graph-sized table per component would
    // amplify scratch memory quadratically; the algorithm borrows one table.
    let size = 2_000;
    let edges: Vec<_> = (0..size).map(|source| (source, source ^ 1, 0)).collect();
    let generic = run(&edges, size, true, StorageMode::Generic, None);
    let auto = run(&edges, size, true, StorageMode::Auto, None);
    assert_eq!(generic, auto);
}
