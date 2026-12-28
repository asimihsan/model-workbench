use std::{convert::Infallible, ops::ControlFlow};

use super::{
    Bound, CheckedTemplate, Diagnostic, GraphCache, GraphSearch, Lasso, Meter, PreparedGraph, Run,
    State, TemporalGraphSession, TemporalQuery, TemporalStep, Value, graph, scc, witness,
};
use crate::search::replay::{ReplayError, ReplayFailure, typed};

/// Result for the selected response and one exact next transition.
#[derive(Debug, PartialEq, Eq)]
pub enum TemporalContinuation {
    Disabled,
    NotYetTriggered,
    Discharged,
    NoFairFailure,
    Failure(Lasso),
}

/// Enabled edges at one verified prefix, in action order followed by stutter.
#[derive(Debug, PartialEq, Eq)]
pub struct TemporalChoices {
    pub steps: Vec<TemporalStep>,
    pub truncated: bool,
}

fn destination(step: &TemporalStep) -> &State {
    match step {
        TemporalStep::Named(edge) => &edge.target,
        TemporalStep::Stutter(target) => target,
    }
}

fn strictly_replay(
    template: &CheckedTemplate,
    query: &TemporalQuery,
    pin: &[Value],
    lasso: &Lasso,
    meter: &Meter,
) -> Result<(), ReplayError> {
    template
        .validate_pinned_lasso(
            query,
            pin,
            lasso.start(),
            lasso.steps.iter().map(Ok::<_, Infallible>),
            meter,
        )
        .map_err(|failure| match failure {
            ReplayFailure::Validation(error) => error,
            ReplayFailure::Decode(never) => match never {},
        })
}

fn matching_branch(
    bound: &Bound<'_>,
    run: &GraphSearch<'_>,
    graph: &graph::Graph,
    source: &State,
    selected: &TemporalStep,
) -> Result<Option<usize>, Diagnostic> {
    // Lookups neither clone discovered states nor intern an untrusted destination.
    for _ in source {
        run.meter.charge()?;
    }
    let endpoint = run.states.index_of(source).ok_or(Diagnostic::InvalidRead)?;
    let target = destination(selected);
    for _ in target {
        run.meter.charge()?;
    }
    let Some(target) = run.states.index_of(target) else {
        return Ok(None);
    };
    for edge in &graph.outgoing[endpoint] {
        run.meter.charge()?;
        let label_matches = match (selected, &edge.label) {
            (TemporalStep::Named(requested), Some(label)) => {
                label.action == requested.action
                    && label.bindings == requested.bindings
                    && bound.template.actions[label.action].name == requested.name
            }
            (TemporalStep::Stutter(_), None) => true,
            _ => false,
        };
        if label_matches && edge.target.index() == target {
            return Ok(Some(target));
        }
    }
    Ok(None)
}

#[derive(Clone, Copy)]
struct Branch<'a> {
    query: &'a TemporalQuery,
    pin: &'a [Value],
    original: &'a Lasso,
    through: usize,
    selected: &'a TemporalStep,
}

impl TemporalGraphSession {
    /// Continue a strictly replayed failure, holding at most one complete graph.
    pub fn continue_pinned_lasso(
        &mut self,
        query: &TemporalQuery,
        pin: &[Value],
        original: &Lasso,
        through: usize,
        selected: &TemporalStep,
        meter: &Meter,
    ) -> Result<TemporalContinuation, ReplayError> {
        let branch = Branch {
            query,
            pin,
            original,
            through,
            selected,
        };
        self.model
            .continue_branch(branch, meter, Some(&mut self.cache))
    }
}

impl CheckedTemplate {
    /// Enumerate at most `limit` choices without exploring the reachable graph.
    pub fn continuation_choices(
        &self,
        query: &TemporalQuery,
        pin: &[Value],
        original: &Lasso,
        through: usize,
        limit: usize,
        meter: &Meter,
    ) -> Result<TemporalChoices, ReplayError> {
        strictly_replay(self, query, pin, original, meter)?;
        let prefix = original.steps.get(..through).ok_or(ReplayError::BadLasso)?;
        let mut steps = Vec::new();
        if limit == 0 {
            // The implicit stutter is enabled even at a deadlock.
            return Ok(TemporalChoices {
                steps,
                truncated: true,
            });
        }
        let source = prefix.last().map_or(&original.initial, destination);
        let bound = self.bind(pin);
        self.execution.charge(meter)?;
        let result = bound.visit_named(source, &mut Run::new(meter), |run, edge| {
            run.meter.charge()?;
            steps.push(TemporalStep::Named(edge));
            if steps.len() == limit {
                // Even if this is the final named edge, a stutter remains.
                return Ok(ControlFlow::Break(()));
            }
            Ok(ControlFlow::Continue(()))
        })?;
        let truncated = result.is_break();
        if !truncated {
            meter.charge()?;
            steps.push(TemporalStep::Stutter(source.clone()));
        }
        Ok(TemporalChoices { steps, truncated })
    }

    /// Strictly validate the original failure, then continue its selected obligation.
    /// `through` counts the original steps kept before `selected`.
    pub fn continue_pinned_lasso(
        &self,
        query: &TemporalQuery,
        pin: &[Value],
        original: &Lasso,
        through: usize,
        selected: &TemporalStep,
        meter: &Meter,
    ) -> Result<TemporalContinuation, ReplayError> {
        let branch = Branch {
            query,
            pin,
            original,
            through,
            selected,
        };
        self.continue_branch(branch, meter, None)
    }

    fn continue_branch(
        &self,
        branch: Branch<'_>,
        meter: &Meter,
        mut cache: Option<&mut GraphCache>,
    ) -> Result<TemporalContinuation, ReplayError> {
        let Branch {
            query,
            pin,
            original,
            through,
            selected,
        } = branch;
        strictly_replay(self, query, pin, original, meter)?;
        let prefix = original.steps.get(..through).ok_or(ReplayError::BadLasso)?;
        if !typed(&self.variables, destination(selected), Some(meter))? {
            return Err(ReplayError::BadEdge(through));
        }
        if let TemporalStep::Named(edge) = selected {
            let action = self
                .actions
                .get(edge.action)
                .filter(|action| action.name == edge.name)
                .ok_or(ReplayError::BadEdge(through))?;
            if !typed(&action.parameters, &edge.bindings, Some(meter))? {
                return Err(ReplayError::BadEdge(through));
            }
        }
        let bound = self.bind(pin);
        self.execution.charge(meter)?;
        let analyze = |run: &GraphSearch<'_>, graph: &graph::Graph| {
            branch.analyze(&bound, run, graph, prefix)
        };
        if let Some(entry) = cache
            .as_deref_mut()
            .and_then(|cache| cache.reuse(pin, meter))
        {
            let run = GraphSearch {
                meter,
                states: &entry.states,
                parents: &entry.parents,
            };
            return analyze(&run, &entry.graph);
        }

        let before = meter.work();
        let mut run = Run::new(meter);
        let graph = graph::Graph::build(&bound, &mut run)?;
        let cost = meter.work() - before;
        let outcome = analyze(&run.graph_search(), &graph);
        if meter.work() != u64::MAX
            && let Some(cache) = cache
        {
            cache.entry = Some(PreparedGraph {
                constants: pin.to_vec(),
                cost,
                graph,
                initialized: run.initialized,
                named_edges: run.stats.named_edges,
                states: run.states,
                parents: run.parents,
            });
        }
        outcome
    }
}

impl Branch<'_> {
    fn analyze(
        &self,
        bound: &Bound<'_>,
        run: &GraphSearch<'_>,
        graph: &graph::Graph,
        prefix: &[TemporalStep],
    ) -> Result<TemporalContinuation, ReplayError> {
        let Branch {
            query,
            pin,
            original,
            through,
            selected,
        } = *self;
        #[cfg(feature = "instrumentation")]
        let _phase = crate::observe::span(crate::observe::Phase::TemporalContinuation);
        let source = prefix.last().map_or(&original.initial, destination);
        let Some(seed) = matching_branch(bound, run, graph, source, selected)? else {
            return Ok(TemporalContinuation::Disabled);
        };
        // Strict replay already proved that the selected obligation remains
        // pending at every state from the recorded trigger through the loop.
        if through < original.trigger {
            return Ok(TemporalContinuation::NotYetTriggered);
        }

        let pending = PendingResponse {
            query,
            initial: &original.initial,
            trigger: original.trigger,
            response: original.response,
            bindings: &original.bindings,
        };
        pending.analyze(
            bound,
            run,
            graph,
            seed,
            prefix.iter().chain(std::iter::once(selected)),
            pin,
        )
    }
}

struct PendingResponse<'a> {
    query: &'a TemporalQuery,
    initial: &'a State,
    trigger: usize,
    response: usize,
    bindings: &'a [Value],
}

impl PendingResponse<'_> {
    fn analyze<'a>(
        &self,
        bound: &Bound<'_>,
        run: &GraphSearch<'_>,
        graph: &graph::Graph,
        seed: usize,
        stem: impl Iterator<Item = &'a TemporalStep>,
        pin: &[Value],
    ) -> Result<TemporalContinuation, ReplayError> {
        let meter = run.meter;
        let clause = &self.query.responses[self.response];
        let lacks_response = |state| {
            let mut context = bound
                .context_with_current(run.states.view(state), &[], self.bindings, Some(meter))
                .with_binding_sorts(&clause.binders);
            clause.response.predicate(&mut context).map(|value| !value)
        };
        if !lacks_response(seed)? {
            return Ok(TemporalContinuation::Discharged);
        }
        let suffix = witness::Suffix::from_pending(graph, meter, seed, lacks_response)?;
        let fairness = bound.ground_fairness(self.query, meter)?;
        let evidence = graph::FairEvidence::build(graph, &fairness, meter)?;
        let Some(component) = scc::fair_component_with_storage(
            graph,
            &evidence,
            &suffix.allowed,
            meter,
            bound.storage.temporal_storage_mode(),
        )?
        else {
            return Ok(TemporalContinuation::NoFairFailure);
        };

        // The arbitrary graph path to the seed is replaced by the verified stem.
        let tail = suffix.lasso(
            bound,
            run,
            graph,
            &component,
            self.response,
            self.bindings.to_vec(),
        )?;
        let mut steps: Vec<_> = stem.cloned().collect();
        let loop_start = steps.len() + (tail.loop_start - tail.trigger);
        steps.extend(tail.steps.into_iter().skip(tail.trigger));
        let extended = Lasso {
            initial: self.initial.clone(),
            steps,
            loop_start,
            trigger: self.trigger,
            response: self.response,
            bindings: self.bindings.to_vec(),
        };
        strictly_replay(bound.template, self.query, pin, &extended, meter)?;
        Ok(TemporalContinuation::Failure(extended))
    }
}

impl CheckedTemplate {
    /// Check one grounded obligation from the end of an exact finite path.
    ///
    /// The supplied obligation is (trigger state index, grounded bindings).
    /// The path is replayed from a legal initial state and must contain the
    /// actual trigger. If its response has already occurred, report discharge
    /// before exploring the reachable graph.
    pub fn continue_pinned_response(
        &self,
        query: &TemporalQuery,
        pin: &[Value],
        initial: &State,
        steps: &[TemporalStep],
        (trigger, bindings): (usize, &[Value]),
        meter: &Meter,
    ) -> Result<TemporalContinuation, ReplayError> {
        let response = self.pinned_response(query, pin, bindings, meter)?;
        let bound = self.bind(pin);
        bound.validate_initial(initial, meter)?;
        self.execution.charge(meter)?;
        let mut endpoint = initial;
        for (index, step) in steps.iter().enumerate() {
            meter.charge()?;
            let legal = match step {
                TemporalStep::Named(edge) => bound.allows_metered(endpoint, edge, Some(meter))?,
                TemporalStep::Stutter(target) => endpoint == target,
            };
            if !legal {
                return Err(ReplayError::BadEdge(index));
            }
            endpoint = destination(step);
        }
        if trigger > steps.len() {
            return Ok(TemporalContinuation::NotYetTriggered);
        }

        let clause = &query.responses[0];
        let trigger_state = trigger
            .checked_sub(1)
            .map_or(initial, |index| destination(&steps[index]));
        let (triggered, discharged) = response.observe(trigger_state, false, meter)?;
        if !triggered {
            return Err(ReplayError::BadLasso);
        }
        if discharged {
            return Ok(TemporalContinuation::Discharged);
        }
        for step in &steps[trigger..] {
            let mut context = bound
                .context(destination(step), &[], bindings, Some(meter))
                .with_binding_sorts(&clause.binders);
            if clause.response.predicate(&mut context)? {
                return Ok(TemporalContinuation::Discharged);
            }
        }

        let mut run = Run::new(meter);
        let graph = graph::Graph::build(&bound, &mut run)?;
        for _ in endpoint {
            meter.charge()?;
        }
        let seed = run
            .states
            .index_of(endpoint)
            .ok_or(Diagnostic::InvalidRead)?;
        PendingResponse {
            query,
            initial,
            trigger,
            response: 0,
            bindings,
        }
        .analyze(&bound, &run.graph_search(), &graph, seed, steps.iter(), pin)
    }
}
