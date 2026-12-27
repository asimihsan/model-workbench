use std::convert::Infallible;

use super::{
    Bound, CheckedTemplate, Diagnostic, Lasso, Meter, Run, State, TemporalQuery, TemporalStep,
    Value, graph, scc, witness,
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
    run: &Run<'_>,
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

impl CheckedTemplate {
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
        let source = prefix.last().map_or(&original.initial, destination);
        let bound = self.bind(pin);
        let mut run = Run::new(meter);
        self.execution.charge(meter)?;
        let graph = graph::Graph::build(&bound, &mut run)?;
        let Some(seed) = matching_branch(&bound, &run, &graph, source, selected)? else {
            return Ok(TemporalContinuation::Disabled);
        };
        // Strict replay already proved that the selected obligation remains
        // pending at every state from the recorded trigger through the loop.
        if through < original.trigger {
            return Ok(TemporalContinuation::NotYetTriggered);
        }

        let clause = &query.responses[original.response];
        let lacks_response = |state| {
            let mut context = bound
                .context_with_current(run.states.view(state), &[], &original.bindings, Some(meter))
                .with_binding_sorts(&clause.binders);
            clause.response.predicate(&mut context).map(|value| !value)
        };
        if !lacks_response(seed)? {
            return Ok(TemporalContinuation::Discharged);
        }
        let suffix = witness::Suffix::from_pending(&graph, meter, seed, lacks_response)?;
        let fairness = bound.ground_fairness(query, meter)?;
        let evidence = graph::FairEvidence::build(&graph, &fairness, meter)?;
        let Some(component) = scc::fair_component_with_storage(
            &graph,
            &evidence,
            &suffix.allowed,
            meter,
            bound.storage.temporal_storage_mode(),
        )?
        else {
            return Ok(TemporalContinuation::NoFairFailure);
        };

        // The suffix builder derives a graph path from an arbitrary initial
        // state to the seed. Replace that path with the selected original prefix
        // before validating the complete witness.
        let tail = suffix.lasso(
            &bound,
            &run.graph_search(),
            &graph,
            &component,
            original.response,
            original.bindings.clone(),
        )?;
        let stem_len = prefix.len() + 1;
        let steps = prefix
            .iter()
            .cloned()
            .chain(std::iter::once(selected.clone()))
            .chain(tail.steps.into_iter().skip(tail.trigger))
            .collect();
        let extended = Lasso {
            initial: original.initial.clone(),
            steps,
            loop_start: stem_len + (tail.loop_start - tail.trigger),
            trigger: original.trigger,
            response: original.response,
            bindings: original.bindings.clone(),
        };
        strictly_replay(self, query, pin, &extended, meter)?;
        Ok(TemporalContinuation::Failure(extended))
    }
}
