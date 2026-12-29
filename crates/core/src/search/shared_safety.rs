//! Experimental shared breadth-first safety search for a single fixed model.
mod instances;
#[cfg(feature = "behavioral-reduction-study")]
mod projected;
pub use instances::SharedInstanceRequest;
#[cfg(feature = "behavioral-reduction-study")]
pub use projected::{SharedProjectedSafetyBatch, SharedProjectedTraversal};

use super::*;

#[derive(Debug)]
pub struct SharedSafetyBatch {
    /// Results retain request order. The shared visited table stays internal.
    pub results: Vec<SharedSafetyResult>,
    /// Work charged for physical seed and edge generation, excluding query
    /// validation, facts and individual predicate costs.
    pub traversal_work: u64,
    pub generated_edges: u64,
}

#[derive(Debug)]
pub struct SharedSafetyResult {
    pub verdict: Verdict,
    pub stats: Stats,
}

struct Slot<'a> {
    query: &'a Query,
    meter: Meter,
    finished: Option<SharedSafetyResult>,
    state_hit: bool,
    initializing: bool,
    initialized: bool,
}

impl<'query> Slot<'query> {
    fn new(query: &'query Query, limit: u64) -> Self {
        Self {
            query,
            meter: Meter::new(Some(limit)),
            finished: None,
            state_hit: false,
            initializing: false,
            initialized: false,
        }
    }

    fn finish(&mut self, verdict: Verdict, states: usize, named_edges: u64) {
        self.finished = Some(SharedSafetyResult {
            verdict,
            stats: Stats {
                work: self.meter.work(),
                states,
                named_edges,
            },
        });
    }
}

struct Batch<'a> {
    slots: Vec<Slot<'a>>,
    charged_traversal: u64,
}

impl<'query> Batch<'query> {
    fn live(&self) -> bool {
        self.slots.iter().any(|slot| slot.finished.is_none())
    }

    fn active(&mut self) -> impl Iterator<Item = &mut Slot<'query>> {
        self.slots.iter_mut().filter(|slot| slot.finished.is_none())
    }

    fn synchronize(&mut self, run: &Run<'_>, named_edges: u64) {
        let now = run.meter.work();
        let cost = now - self.charged_traversal;
        self.charged_traversal = now;
        let states = run.states.len();
        for slot in self.active() {
            if !slot.meter.charge_unit_prefix(cost) {
                slot.finish(Verdict::Cutoff, states, named_edges);
            }
        }
    }

    fn examine_state(&mut self, bound: &Bound<'_>, run: &Run<'_>, state: &State) {
        for slot in self.active().filter(|slot| !slot.query.is_transition()) {
            match slot.query.expression().predicate(&mut bound.context(
                state,
                &[],
                &[],
                Some(&slot.meter),
            )) {
                Ok(holds) => slot.state_hit = !holds,
                Err(error) => {
                    slot.finish(evaluation(error), run.states.len(), run.stats.named_edges)
                }
            }
        }
    }

    fn finish_state_hits(&mut self, run: &Run<'_>, actions: &[Action], index: usize) {
        for slot in self.active().filter(|slot| slot.state_hit) {
            slot.finish(
                Verdict::Violation(run.witness(index, actions)),
                run.states.len(),
                run.stats.named_edges,
            );
        }
    }

    fn examine_edge(
        &mut self,
        bound: &Bound<'_>,
        run: &Run<'_>,
        index: usize,
        source: &State,
        edge: &Edge,
    ) {
        for slot in self.active().filter(|slot| slot.query.is_transition()) {
            let verdict = match slot.query.expression().predicate(&mut bound.context(
                source,
                &edge.target,
                &[],
                Some(&slot.meter),
            )) {
                Ok(true) => continue,
                Ok(false) => {
                    let mut witness = run.witness(index, &bound.template.actions);
                    witness.edges.push(edge.clone());
                    Verdict::Violation(witness)
                }
                Err(Diagnostic::WorkLimit) => Verdict::Cutoff,
                Err(error) => Verdict::TransitionPredicateError(error),
            };
            slot.finish(verdict, run.states.len(), run.stats.named_edges);
        }
    }

    fn finish_remaining(&mut self, run: &Run<'_>, verdict: Verdict) {
        self.synchronize(run, run.stats.named_edges);
        for slot in self.active() {
            slot.finish(verdict.clone(), run.states.len(), run.stats.named_edges);
        }
    }

    fn next_generation(&self, physical: &Meter) -> ControlFlow<()> {
        let remaining = self
            .slots
            .iter()
            .filter(|slot| slot.finished.is_none())
            .map(|slot| slot.meter.remaining())
            .max();
        match remaining {
            Some(remaining) => {
                physical.bound_remaining(remaining);
                ControlFlow::Continue(())
            }
            None => ControlFlow::Break(()),
        }
    }
}

impl CheckedModel {
    /// Share one labeled traversal for safety properties of this fixed model.
    /// Each request keeps its own allowance and the ordinary search's witness
    /// order, work and prefix counters. Reachability queries are unsupported.
    pub fn run_shared_safety(&self, requests: &[(&Query, u64)]) -> Option<SharedSafetyBatch> {
        compatible(requests).then(|| self.bound().shared_safety(requests))
    }
}

fn compatible(requests: &[(&Query, u64)]) -> bool {
    requests.iter().all(|(query, _)| query.is_invariant())
}

impl CheckedTemplate {
    /// Study safety checks only when every declared constant is fixed.
    pub fn study_fixed_safety(
        &self,
        requests: &[(&Query, u64)],
        share: bool,
    ) -> Option<(Vec<SharedSafetyResult>, Option<SharedTraversal>)> {
        if !compatible(requests) {
            return None;
        }
        let constants = self
            .static_part
            .fixed
            .iter()
            .cloned()
            .collect::<Option<Vec<_>>>()?;
        let bound = self.bind(&constants);
        if share {
            let batch = bound.shared_safety(requests);
            Some((
                batch.results,
                Some(SharedTraversal {
                    work: batch.traversal_work,
                    named_edges: batch.generated_edges,
                }),
            ))
        } else {
            let results = requests
                .iter()
                .map(|&(query, limit)| {
                    let meter = Meter::new(Some(limit));
                    let mut run = Run::new(&meter);
                    let verdict = bound
                        .search_fixed(query, &mut run)
                        .unwrap_or_else(|verdict| verdict);
                    SharedSafetyResult {
                        verdict,
                        stats: Stats {
                            work: meter.work(),
                            states: run.states.len(),
                            named_edges: run.stats.named_edges,
                        },
                    }
                })
                .collect();
            Some((results, None))
        }
    }
}

#[derive(Debug)]
pub struct SharedTraversal {
    pub work: u64,
    pub named_edges: u64,
}

impl Bound<'_> {
    fn shared_safety(&self, requests: &[(&Query, u64)]) -> SharedSafetyBatch {
        let mut batch = Batch {
            slots: requests
                .iter()
                .map(|&(query, limit)| Slot::new(query, limit))
                .collect(),
            charged_traversal: 0,
        };
        for slot in &mut batch.slots {
            match self.preflight_fixed(slot.query, &slot.meter) {
                Ok(true) => {}
                Ok(false) => slot.finish(Verdict::NoInstance, 0, 0),
                Err(verdict) => slot.finish(verdict, 0, 0),
            }
        }
        let traversal = self.run_shared_walk(&mut batch);
        SharedSafetyBatch {
            results: batch
                .slots
                .into_iter()
                .map(|slot| slot.finished.expect("every query has a result"))
                .collect(),
            traversal_work: traversal.work,
            generated_edges: traversal.named_edges,
        }
    }

    fn run_shared_walk(&self, batch: &mut Batch<'_>) -> SharedTraversal {
        let meter = Meter::new(Some(0));
        let mut run = Run::new(&meter);
        if batch.next_generation(&meter).is_continue() {
            let result = self.shared_walk(&mut run, batch);
            batch.finish_remaining(&run, result.unwrap_or_else(evaluation));
        }
        SharedTraversal {
            work: meter.work(),
            named_edges: run.stats.named_edges,
        }
    }

    fn shared_walk(&self, run: &mut Run<'_>, batch: &mut Batch<'_>) -> Result<Verdict, Diagnostic> {
        self.shared_walk_admitted(run, batch, |_, _| Ok(true))
    }

    fn shared_walk_admitted(
        &self,
        run: &mut Run<'_>,
        batch: &mut Batch<'_>,
        mut admit: impl FnMut(&State, &Meter) -> Result<bool, Diagnostic>,
    ) -> Result<Verdict, Diagnostic> {
        for slot in batch.active() {
            slot.initializing = true;
        }
        let seeds = self.visit_initial(run.meter, |state| {
            batch.synchronize(run, run.stats.named_edges);
            for slot in batch.active() {
                slot.initialized = true;
            }
            if batch.next_generation(run.meter).is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let admitted = admit(&state, run.meter);
            batch.synchronize(run, run.stats.named_edges);
            if admitted? && batch.live() {
                batch.examine_state(self, run, &state);
                if batch.live() {
                    let row = run.states.row(&state)?;
                    let index = run.insert(row, None)?;
                    batch.finish_state_hits(run, &self.template.actions, index);
                }
            }
            Ok(batch.next_generation(run.meter))
        })?;
        if seeds.is_break() {
            return Ok(Verdict::Holds);
        }
        batch.synchronize(run, run.stats.named_edges);
        // A finished slot retains its own cutoff phase even if other rows continue.
        for slot in batch.active() {
            slot.initializing = false;
        }
        if run.states.is_empty() {
            return Ok(Verdict::NoInitialState);
        }
        let mut source_index = 0;
        while batch.live() && source_index < run.states.len() {
            let source = run.states.get(source_index);
            let visited = self.visit_named(&source, run, |run, edge| {
                // Generation increments the shared edge counter before the
                // callback. A query that could not pay for generation did
                // not reach this named edge.
                batch.synchronize(run, run.stats.named_edges.saturating_sub(1));
                batch.examine_edge(self, run, source_index, &source, &edge);
                if batch.next_generation(run.meter).is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let admitted = admit(&edge.target, run.meter);
                batch.synchronize(run, run.stats.named_edges);
                if admitted? && batch.live() {
                    let row = self.successor_row(run, source_index, &edge)?;
                    if !run.states.contains(&row) {
                        batch.examine_state(self, run, &edge.target);
                        if batch.live() {
                            let taken = run.ground(edge.action, edge.bindings);
                            let target = run.insert(row, Some((source_index, taken)))?;
                            batch.finish_state_hits(run, &self.template.actions, target);
                        }
                    }
                }
                Ok(batch.next_generation(run.meter))
            })?;
            batch.synchronize(run, run.stats.named_edges);
            if visited.is_break() || batch.next_generation(run.meter).is_break() {
                break;
            }
            source_index += 1;
        }
        Ok(Verdict::Holds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Read;

    #[test]
    fn transition_violation_precedes_insertion_failure_for_the_same_destination() {
        let bit = |value| Expr::Literal(Sort::Bool, Value::Bool(value));
        let model = Model {
            constants: vec![],
            variables: vec![Sort::Bool; 2],
            facts: vec![],
            init: Expr::And(
                (0..2)
                    .map(|index| Expr::Not(Box::new(Expr::Read(Read::Current(index)))))
                    .collect(),
            ),
            actions: (0..2)
                .map(|index| Action {
                    name: if index == 0 { "left" } else { "right" }.into(),
                    parameters: vec![],
                    step: Step::Update {
                        guard: bit(true),
                        writes: vec![(index, bit(true))],
                    },
                })
                .collect(),
        }
        .check()
        .unwrap();
        let state = Query::Invariant(Expr::Not(Box::new(Expr::Read(Read::Current(1)))));
        let edge = Query::TransitionInvariant(Expr::Not(Box::new(Expr::Read(Read::Next(1)))));
        let bound = model.bound();
        let mut batch = Batch {
            slots: [&state, &edge]
                .into_iter()
                .map(|query| Slot::new(query, 1000))
                .collect(),
            charged_traversal: 0,
        };
        let meter = Meter::new(Some(1000));
        let mut run = Run {
            states: States::numbered_to(1),
            ..Run::new(&meter)
        };
        let result = bound.shared_walk(&mut run, &mut batch);
        assert_eq!(result, Err(Diagnostic::StateLimit));
        batch.finish_remaining(&run, result.unwrap_or_else(evaluation));
        let state_result = batch.slots[0].finished.as_ref().unwrap();
        assert_eq!(
            state_result.verdict,
            Verdict::EvaluationError(Diagnostic::StateLimit)
        );
        let edge_result = batch.slots[1].finished.as_ref().unwrap();
        let Verdict::Violation(witness) = &edge_result.verdict else {
            panic!("expected a transition violation on the second edge");
        };
        assert_eq!(witness.edges[0].name.as_ref(), "right");
        assert!(model.validate_witness(&edge, witness, None).0.is_ok());
        assert_eq!(state_result.stats.named_edges, 2);
        assert_eq!(edge_result.stats.named_edges, 2);
        assert_eq!(state_result.stats.states, 2);
        assert_eq!(edge_result.stats.states, 2);
    }
}
