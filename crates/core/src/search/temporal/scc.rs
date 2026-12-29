use super::{members::Members, seen::Seen};
use crate::StorageMode;
#[cfg(test)]
use crate::storage::TouchedSlots;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::fairness::fair_on_loop;
use super::graph::{FairEvidence, Graph};
use super::{Diagnostic, FairnessKind, Meter};

/// One state to visit, with an optional required outgoing edge.
pub(super) type Waypoint = (usize, Option<usize>);

pub(super) struct Component {
    pub members: Members,
    pub waypoints: Vec<Waypoint>,
}

#[cfg(test)]
fn components(
    graph: &Graph,
    allowed: &BTreeSet<usize>,
    meter: &Meter,
) -> Result<Vec<BTreeSet<usize>>, Diagnostic> {
    components_with_scratch(
        graph,
        &Members::new(allowed.iter().copied(), StorageMode::Generic),
        meter,
        None,
        StorageMode::Generic,
    )
    .map(|parts| {
        parts
            .into_iter()
            .map(|part| part.iter().copied().collect())
            .collect()
    })
}

fn components_with_scratch(
    graph: &Graph,
    allowed: &Members,
    meter: &Meter,
    #[cfg(test)] dense: Option<&mut TouchedSlots<()>>,
    mode: StorageMode,
) -> Result<Vec<Members>, Diagnostic> {
    let mut result = topological_components(
        graph,
        allowed,
        meter,
        #[cfg(test)]
        dense,
        mode,
    )?;
    result.sort_by_key(|part| part.first().copied());
    Ok(result)
}

/// Condensation order with source components before their successors.
pub(super) fn topological_components(
    graph: &Graph,
    allowed: &Members,
    meter: &Meter,
    #[cfg(test)] dense: Option<&mut TouchedSlots<()>>,
    mode: StorageMode,
) -> Result<Vec<Members>, Diagnostic> {
    #[cfg(test)]
    let mut seen = Seen::new(dense);
    #[cfg(not(test))]
    let mut seen = Seen::new();
    let mut order = Vec::new();
    for &root in allowed.iter() {
        meter.charge()?;
        if !seen.insert(root) {
            continue;
        }
        let mut stack = vec![(root, 0)];
        while let Some((source, next)) = stack.last_mut() {
            meter.charge()?;
            if let Some(edge) = graph.outgoing[*source].get(*next) {
                *next += 1;
                if allowed.contains(&edge.target.index()) && seen.insert(edge.target.index()) {
                    stack.push((edge.target.index(), 0));
                }
            } else {
                order.push(*source);
                stack.pop();
            }
        }
    }
    seen.clear();
    let mut result = Vec::new();
    for root in order.into_iter().rev() {
        meter.charge()?;
        if !seen.insert(root) {
            continue;
        }
        let mut part = Vec::new();
        let mut stack = vec![root];
        while let Some(target) = stack.pop() {
            meter.charge()?;
            part.push(target);
            for &(source, _) in &graph.incoming[target] {
                meter.charge()?;
                if allowed.contains(&source) && seen.insert(source) {
                    stack.push(source);
                }
            }
        }
        result.push(Members::new(part, mode));
    }
    Ok(result)
}

enum Assessment {
    Discard,
    Refine(Members),
    Accept(Vec<Waypoint>),
}

fn assess(
    graph: &Graph,
    evidence: &FairEvidence,
    members: &Members,
    meter: &Meter,
) -> Result<Assessment, Diagnostic> {
    // Obligations disabled throughout the component already hold. Only keep
    // evidence for rules that are enabled here or occur on an internal edge.
    let mut observed = BTreeMap::<usize, (usize, Option<Waypoint>)>::new();
    for &source in members.iter() {
        meter.charge()?;
        for rule in evidence.enabled[source].iter() {
            meter.charge()?;
            observed.entry(rule).or_default().0 += 1;
        }
        for (edge_index, link) in graph.outgoing[source].iter().enumerate() {
            meter.charge()?;
            if members.contains(&link.target.index()) {
                for &rule in evidence.lookup.matching_link(source, link) {
                    let rule = rule.index();
                    meter.charge()?;
                    observed
                        .entry(rule)
                        .or_default()
                        .1
                        .get_or_insert((source, Some(edge_index)));
                }
            }
        }
    }
    let mut prune = BTreeSet::new();
    for (&rule, &(count, occurrence)) in &observed {
        meter.charge()?;
        let strong = evidence.lookup.kinds[rule] == FairnessKind::Strong;
        if !fair_on_loop!(
            strong,
            count != 0,
            count == members.len(),
            occurrence.is_some()
        ) {
            if !strong {
                // Every member enables this weak obligation. With no internal
                // occurrence, no closed subwalk of this component can satisfy it.
                return Ok(Assessment::Discard);
            }
            // Any fair subwalk must omit every state enabling a strong
            // obligation that cannot occur anywhere in the component.
            prune.insert(rule);
        }
    }
    if !prune.is_empty() {
        let mut retained = Vec::new();
        for &state in members.iter() {
            meter.charge()?;
            let mut remove = false;
            for rule in evidence.enabled[state].iter() {
                meter.charge()?;
                if prune.contains(&rule) {
                    remove = true;
                    break;
                }
            }
            if !remove {
                retained.push(state);
            }
        }
        return Ok(Assessment::Refine(Members::new(
            retained,
            members.storage_mode(),
        )));
    }
    let mut waypoints = BTreeSet::from_iter(all_members(members, meter)?);
    for (_, occurrence) in observed.into_values() {
        meter.charge()?;
        if let Some(waypoint) = occurrence {
            waypoints.remove(&(waypoint.0, None));
            waypoints.insert(waypoint);
        }
    }
    Ok(Assessment::Accept(waypoints.into_iter().collect()))
}

fn all_members(members: &Members, meter: &Meter) -> Result<Vec<Waypoint>, Diagnostic> {
    let mut waypoints = Vec::new();
    for &state in members.iter() {
        meter.charge()?;
        waypoints.push((state, None));
    }
    Ok(waypoints)
}

#[cfg(test)]
pub(super) fn fair_component(
    graph: &Graph,
    evidence: &FairEvidence,
    allowed: &BTreeSet<usize>,
    meter: &Meter,
) -> Result<Option<Component>, Diagnostic> {
    fair_component_with_storage(graph, evidence, allowed, meter, StorageMode::Generic)
}

pub(super) fn fair_component_with_storage(
    graph: &Graph,
    evidence: &FairEvidence,
    allowed: &BTreeSet<usize>,
    meter: &Meter,
    mode: StorageMode,
) -> Result<Option<Component>, Diagnostic> {
    #[cfg(feature = "instrumentation")]
    let _phase = crate::observe::span(crate::observe::Phase::TemporalScc);
    for &state in allowed {
        meter.charge()?;
        // A stutter is fair when no obligation is enabled at this state.
        if evidence.enabled[state].is_empty() {
            return Ok(Some(Component {
                members: Members::new([state], mode),
                waypoints: vec![],
            }));
        }
    }
    let allowed = Members::new(allowed.iter().copied(), mode);
    #[cfg(test)]
    let mut scratch = (mode == StorageMode::Auto).then(|| TouchedSlots::new(graph.outgoing.len()));
    #[cfg(test)]
    let mut discover =
        |members: &Members| components_with_scratch(graph, members, meter, scratch.as_mut(), mode);
    #[cfg(not(test))]
    let discover = |members: &Members| components_with_scratch(graph, members, meter, mode);
    let mut pending = VecDeque::from(discover(&allowed)?);
    while let Some(members) = pending.pop_front() {
        meter.charge()?;
        match assess(graph, evidence, &members, meter)? {
            Assessment::Discard => {}
            Assessment::Refine(retained) => {
                for part in discover(&retained)?.into_iter().rev() {
                    pending.push_front(part);
                }
            }
            Assessment::Accept(waypoints) => {
                return Ok(Some(Component { members, waypoints }));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::super::{GroundAction, GroundFairness, graph::Link};
    use super::*;

    #[test]
    fn strong_refinement_meters_recomputation_after_removing_enabled_states() {
        let exits_suffix = GroundAction {
            action: 0,
            bindings: vec![],
        };
        let cycles_inside = GroundAction {
            action: 1,
            bindings: vec![],
        };
        let graph = Graph {
            outgoing: vec![
                vec![
                    Link {
                        target: super::super::ids::StateId::checked(1, 4).unwrap(),
                        label: Some(cycles_inside.clone().into()),
                    },
                    Link {
                        target: super::super::ids::StateId::checked(3, 4).unwrap(),
                        label: Some(exits_suffix.clone().into()),
                    },
                ],
                vec![
                    Link {
                        target: super::super::ids::StateId::checked(0, 4).unwrap(),
                        label: Some(cycles_inside.clone().into()),
                    },
                    Link {
                        target: super::super::ids::StateId::checked(2, 4).unwrap(),
                        label: Some(cycles_inside.clone().into()),
                    },
                ],
                vec![Link {
                    target: super::super::ids::StateId::checked(1, 4).unwrap(),
                    label: Some(cycles_inside.clone().into()),
                }],
                vec![Link {
                    target: super::super::ids::StateId::checked(3, 4).unwrap(),
                    label: None,
                }],
            ]
            .into(),
            incoming: vec![
                vec![(1, 0)],
                vec![(0, 0), (2, 0)],
                vec![(1, 1)],
                vec![(0, 1), (3, 0)],
            ]
            .into(),
        };
        let evidence = FairEvidence::build(
            &graph,
            &[
                GroundFairness {
                    kind: FairnessKind::Strong,
                    key: exits_suffix,
                },
                GroundFairness {
                    kind: FairnessKind::Strong,
                    key: cycles_inside,
                },
            ],
            &Meter::new(None),
        )
        .unwrap();
        let allowed = BTreeSet::from([0, 1, 2]);
        let meter = Meter::new(None);
        for &state in &allowed {
            assert!(!evidence.enabled[state].is_empty());
            meter.charge().unwrap(); // Initial search for a fair stutter.
        }
        let first = components(&graph, &allowed, &meter).unwrap();
        assert_eq!(first, vec![allowed.clone()]);
        meter.charge().unwrap();
        let Assessment::Refine(retained) = assess(
            &graph,
            &evidence,
            &Members::new(first[0].iter().copied(), StorageMode::Generic),
            &meter,
        )
        .unwrap() else {
            panic!("state 0 is enabled via a target excluded from the suffix")
        };
        assert_eq!(retained, BTreeSet::from([1, 2]));
        let cap = meter.work();
        let meter = Meter::new(Some(cap));
        assert!(matches!(
            fair_component(&graph, &evidence, &allowed, &meter),
            Err(Diagnostic::WorkLimit),
        ));
        assert_eq!(meter.work(), cap);
        let found = fair_component(&graph, &evidence, &allowed, &Meter::new(None))
            .unwrap()
            .unwrap();
        assert_eq!(found.members, retained);
    }
}
