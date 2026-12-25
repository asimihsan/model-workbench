use super::{
    ids::{RuleId, StateId},
    rows::Rows,
    rule_set::RuleSet,
};
#[cfg(test)]
use crate::storage::TouchedSlots;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::rc::Rc;

use super::{Bound, Diagnostic, FairnessKind, GroundAction, GroundFairness, Meter, Run};

#[derive(Debug)]
pub(super) struct Link {
    pub target: StateId,
    /// No label denotes the implicit stutter.
    pub label: Option<Rc<GroundAction>>,
}

#[derive(Debug)]
pub(super) struct Graph {
    pub outgoing: Rows<Link>,
    pub incoming: Rows<(usize, usize)>,
}

impl Graph {
    pub fn build(bound: &Bound<'_>, run: &mut Run<'_>) -> Result<Self, Diagnostic> {
        #[cfg(feature = "instrumentation")]
        let _phase = crate::observe::span(crate::observe::Phase::TemporalGraph);
        let meter = run.meter;
        let _ = bound.visit_initial(meter, |state| {
            run.initialized = true;
            let row = run.states.row(&state)?;
            run.insert(row, None)?;
            Ok::<_, Diagnostic>(ControlFlow::<()>::Continue(()))
        })?;
        let mode = bound.storage.temporal_storage_mode();
        let mut outgoing = Rows::new(mode);
        #[cfg(test)]
        let mut incoming_counts = Vec::<usize>::new();
        #[cfg(not(test))]
        let incoming_counts = Vec::<usize>::new();
        let mut source = 0;
        while source < run.states.len() {
            meter.charge()?;
            let state = run.states.get(source);
            let mut edges = Vec::new();
            let _ = bound.visit_named(&state, run, |run, edge| {
                meter.charge()?;
                let label = run.ground(edge.action, edge.bindings);
                let row = run.states.row(&edge.target)?;
                let target = run.insert(row, Some((source, Rc::clone(&label))))?;
                #[cfg(test)]
                if mode == crate::StorageMode::Auto {
                    incoming_counts.resize(run.states.len(), 0);
                    incoming_counts[target] += 1;
                }
                edges.push(Link {
                    target: StateId::checked(target, run.states.len()).expect("inserted state"),
                    label: Some(label),
                });
                Ok(ControlFlow::<()>::Continue(()))
            })?;
            meter.charge()?;
            #[cfg(test)]
            if mode == crate::StorageMode::Auto {
                incoming_counts.resize(run.states.len(), 0);
                incoming_counts[source] += 1;
            }
            edges.push(Link {
                target: StateId::checked(source, run.states.len()).expect("discovered state"),
                label: None,
            });
            outgoing.push(edges);
            source += 1;
        }
        let incoming = Rows::incoming(&outgoing, incoming_counts, meter, mode)?;
        Ok(Self { outgoing, incoming })
    }
}

pub(super) struct FairLookup {
    rules: BTreeMap<GroundAction, Vec<RuleId>>,
    pub kinds: Vec<FairnessKind>,
}

impl FairLookup {
    pub fn build(fairness: &[GroundFairness], meter: &Meter) -> Result<Self, Diagnostic> {
        let mut rules = BTreeMap::<_, Vec<_>>::new();
        let mut kinds = Vec::new();
        for (index, rule) in fairness.iter().enumerate() {
            meter.charge()?;
            rules
                .entry(rule.key.clone())
                .or_default()
                .push(RuleId::checked(index, fairness.len()).expect("enumerated rule"));
            kinds.push(rule.kind);
        }
        Ok(Self { rules, kinds })
    }

    pub fn matched(&self, key: &GroundAction) -> &[RuleId] {
        self.rules.get(key).map_or(&[], Vec::as_slice)
    }

    pub fn matching_link(&self, source: usize, link: &Link) -> &[RuleId] {
        if source == link.target.index() {
            &[]
        } else {
            link.label.as_ref().map_or(&[], |key| self.matched(key))
        }
    }
}

pub(super) struct FairEvidence {
    pub lookup: FairLookup,
    /// A rule is enabled if a state-changing matching edge exists in the full graph.
    pub enabled: Vec<RuleSet>,
}

impl FairEvidence {
    #[cfg(not(test))]
    pub fn build(
        graph: &Graph,
        fairness: &[GroundFairness],
        meter: &Meter,
    ) -> Result<Self, Diagnostic> {
        let lookup = FairLookup::build(fairness, meter)?;
        let mut enabled = Vec::new();
        for (source, edges) in graph.outgoing.iter().enumerate() {
            meter.charge()?;
            let mut generic = BTreeSet::new();
            for edge in edges {
                meter.charge()?;
                for &rule in lookup.matching_link(source, edge) {
                    meter.charge()?;
                    generic.insert(rule.index());
                }
            }
            enabled.push(RuleSet::Generic(generic));
        }
        Ok(Self { lookup, enabled })
    }
    #[cfg(test)]
    pub fn build(
        graph: &Graph,
        fairness: &[GroundFairness],
        meter: &Meter,
    ) -> Result<Self, Diagnostic> {
        let lookup = FairLookup::build(fairness, meter)?;
        let mut enabled = Vec::new();
        let dense = matches!(graph.outgoing, Rows::Packed { .. });
        let mut scratch = dense.then(|| TouchedSlots::new(fairness.len()));
        for (source, edges) in graph.outgoing.iter().enumerate() {
            meter.charge()?;
            let mut row = Vec::new();
            let mut generic = BTreeSet::new();
            if let Some(scratch) = &mut scratch {
                scratch.clear();
            }
            for edge in edges {
                meter.charge()?;
                for &rule in lookup.matching_link(source, edge) {
                    meter.charge()?;
                    if let Some(scratch) = &mut scratch {
                        if scratch.insert(rule.index(), ()) {
                            row.push(rule.index());
                        }
                    } else {
                        generic.insert(rule.index());
                    }
                }
            }
            enabled.push(if dense {
                row.sort_unstable();
                RuleSet::from_sorted(row, fairness.len(), true)
            } else {
                RuleSet::Generic(generic)
            });
        }
        Ok(Self { lookup, enabled })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::states::{States, tests::latches};
    use crate::{Expr, Sort, Template, Value};

    #[test]
    fn repeated_matches_deduplicate_storage_but_charge_every_occurrence() {
        let key = GroundAction {
            action: 0,
            bindings: vec![],
        };
        let fairness: Vec<_> = (0..1_000)
            .map(|_| GroundFairness {
                kind: FairnessKind::Weak,
                key: key.clone(),
            })
            .collect();
        let mut totals = Vec::new();
        for mode in [crate::StorageMode::Generic, crate::StorageMode::Auto] {
            let mut outgoing = Rows::new(mode);
            let mut row: Vec<_> = (0..500)
                .map(|_| Link {
                    target: StateId::checked(1, 2).unwrap(),
                    label: Some(key.clone().into()),
                })
                .collect();
            row.push(Link {
                target: StateId::checked(0, 2).unwrap(),
                label: None,
            });
            outgoing.push(row);
            outgoing.push(vec![Link {
                target: StateId::checked(1, 2).unwrap(),
                label: None,
            }]);
            let incoming =
                Rows::incoming(&outgoing, vec![1, 501], &Meter::new(None), mode).unwrap();
            let meter = Meter::new(None);
            let evidence =
                FairEvidence::build(&Graph { outgoing, incoming }, &fairness, &meter).unwrap();
            assert_eq!(
                evidence.enabled[0].iter().collect::<Vec<_>>(),
                (0..1_000).collect::<Vec<_>>()
            );
            assert!(evidence.enabled[1].is_empty());
            if mode == crate::StorageMode::Generic {
                // The reference never retains a Vec of 500,000 duplicates.
                assert!(matches!(evidence.enabled[0], RuleSet::Generic(_)));
            }
            totals.push(meter.work());
        }
        assert_eq!(totals, [501_504, 501_504]);
    }

    #[test]
    fn graph_cutoff_after_initial_states_cannot_return_an_incomplete_graph() {
        let model = Template {
            constants: vec![],
            variables: vec![Sort::Bool],
            facts: vec![],
            init: Expr::Literal(Sort::Bool, Value::Bool(true)),
            actions: vec![],
        }
        .check()
        .unwrap();
        let meter = Meter::new(None);
        let complete = Graph::build(&model.bind(&[]), &mut Run::new(&meter)).unwrap();
        assert_eq!(complete.outgoing.len(), 2);
        let cap = meter.work() - 1;
        let meter = Meter::new(Some(cap));
        let mut run = Run::new(&meter);
        assert!(matches!(
            Graph::build(&model.bind(&[]), &mut run),
            Err(Diagnostic::WorkLimit)
        ));
        assert!(run.initialized);
        assert_eq!(run.states.len(), 2);
        assert_eq!(meter.work(), cap);
    }

    #[test]
    fn a_graph_with_too_many_states_to_number_is_an_error() {
        let meter = Meter::new(None);
        for all_initial in [true, false] {
            let model = latches(all_initial);
            for last in 0..=8 {
                let mut run = Run {
                    states: States::numbered_to(last),
                    ..Run::new(&meter)
                };
                match Graph::build(&model.bind(&[]), &mut run) {
                    Ok(graph) => assert!(last >= 7 && graph.outgoing.len() == 8),
                    Err(error) => assert!(last < 7 && error == Diagnostic::StateLimit),
                }
            }
        }
    }
}
