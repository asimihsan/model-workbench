use super::path_table::PathTable;
use std::collections::{BTreeSet, VecDeque};

use super::graph::Graph;
use super::scc::Component;
use super::{Bound, Diagnostic, Edge, GraphSearch, Lasso, Meter, Response, TemporalStep, Value};

/// Q-free states reachable from at least one P and !Q trigger.
pub(super) struct Suffix {
    pub allowed: BTreeSet<usize>,
    parents: Vec<Option<(usize, usize)>>,
}

impl Suffix {
    pub fn build(
        bound: &Bound<'_>,
        run: &GraphSearch<'_>,
        graph: &Graph,
        response: &Response,
        bindings: &[Value],
        observe: impl FnOnce(bool, usize),
    ) -> Result<Self, Diagnostic> {
        Self::build_with_view(
            bound,
            run,
            graph,
            response,
            bindings,
            |index| run.states.view(index),
            observe,
        )
    }

    fn build_with_view<'a>(
        bound: &Bound<'_>,
        run: &GraphSearch<'_>,
        graph: &Graph,
        response: &Response,
        bindings: &[Value],
        view: impl Fn(usize) -> crate::expression::Current<'a, Value>,
        observe: impl FnOnce(bool, usize),
    ) -> Result<Self, Diagnostic> {
        #[cfg(feature = "instrumentation")]
        let _phase = crate::observe::span(crate::observe::Phase::TemporalSuffix);
        let meter = run.meter;
        let mut allowed = BTreeSet::new();
        let mut parents = Vec::new();
        // P is evaluated at every reachable state. Q is needed only for a
        // trigger or a destination on a suffix whose response is still unmet.
        let mut q_free = vec![None; run.states.len()];
        let mut queue = VecDeque::new();
        let mut triggered = false;
        for (ordinal, cached) in q_free.iter_mut().enumerate() {
            meter.charge()?;
            let mut context = bound
                .context_with_current(view(ordinal), &[], bindings, Some(meter))
                .with_binding_sorts(&response.binders);
            parents.push(None);
            if response.trigger.predicate(&mut context)? {
                triggered = true;
                let lacks_response = !response.response.predicate(&mut context)?;
                *cached = Some(lacks_response);
                if lacks_response {
                    allowed.insert(ordinal);
                    queue.push_back(ordinal);
                }
            }
        }
        observe(triggered, queue.len());
        while let Some(source) = queue.pop_front() {
            meter.charge()?;
            for (ordinal, edge) in graph.outgoing[source].iter().enumerate() {
                meter.charge()?;
                let lacks_response = match q_free[edge.target.index()] {
                    Some(cached) => cached,
                    None => {
                        let mut context = bound
                            .context_with_current(
                                view(edge.target.index()),
                                &[],
                                bindings,
                                Some(meter),
                            )
                            .with_binding_sorts(&response.binders);
                        let value = !response.response.predicate(&mut context)?;
                        q_free[edge.target.index()] = Some(value);
                        value
                    }
                };
                if lacks_response && allowed.insert(edge.target.index()) {
                    parents[edge.target.index()] = Some((source, ordinal));
                    queue.push_back(edge.target.index());
                }
            }
        }
        Ok(Self { allowed, parents })
    }

    pub fn lasso(
        &self,
        bound: &Bound<'_>,
        run: &GraphSearch<'_>,
        graph: &Graph,
        component: &Component,
        response: usize,
        bindings: Vec<Value>,
    ) -> Result<Lasso, Diagnostic> {
        #[cfg(feature = "instrumentation")]
        let _phase = crate::observe::span(crate::observe::Phase::TemporalWitness);
        let meter = run.meter;
        let root = *component.members.first().ok_or(Diagnostic::InvalidRead)?;
        let mut from_trigger = Vec::new();
        let mut seed = root;
        while let Some((source, edge)) = self.parents[seed] {
            meter.charge()?;
            from_trigger.push((source, edge));
            seed = source;
        }
        let mut prefix = Vec::new();
        let mut initial = seed;
        while let Some((source, taken)) = &run.parents[initial] {
            meter.charge()?;
            prefix.push(TemporalStep::Named(Edge {
                action: taken.action,
                name: bound.template.actions[taken.action].name.clone(),
                bindings: taken.bindings.clone(),
                target: run.states.get(initial),
            }));
            initial = *source;
        }
        prefix.reverse();
        let trigger = prefix.len();
        for (source, ordinal) in from_trigger.into_iter().rev() {
            append_step(&mut prefix, bound, run, graph, source, ordinal)?;
        }
        let loop_start = prefix.len();
        if !component.waypoints.is_empty() {
            let paths = Paths::new(
                graph,
                &component.members,
                root,
                meter,
                bound.storage.temporal_storage_mode(),
            )?;
            for &(source, edge) in &component.waypoints {
                meter.charge()?;
                let mut outbound = Vec::new();
                let mut cursor = source;
                while cursor != root {
                    meter.charge()?;
                    let (parent, step) = paths.from_root[&cursor];
                    outbound.push((parent, step));
                    cursor = parent;
                }
                for (parent, step) in outbound.into_iter().rev() {
                    append_step(&mut prefix, bound, run, graph, parent, step)?;
                }
                let mut target = source;
                if let Some(edge) = edge {
                    target = append_step(&mut prefix, bound, run, graph, source, edge)?;
                }
                while target != root {
                    let step = paths.to_root[&target];
                    target = append_step(&mut prefix, bound, run, graph, target, step)?;
                }
            }
        }
        if prefix.len() == loop_start {
            meter.charge()?;
            prefix.push(TemporalStep::Stutter(run.states.get(root)));
        }
        Ok(Lasso {
            initial: run.states.get(initial),
            steps: prefix,
            loop_start,
            trigger,
            response,
            bindings,
        })
    }
}

fn append_step(
    steps: &mut Vec<TemporalStep>,
    bound: &Bound<'_>,
    run: &GraphSearch<'_>,
    graph: &Graph,
    source: usize,
    ordinal: usize,
) -> Result<usize, Diagnostic> {
    run.meter.charge()?;
    let edge = &graph.outgoing[source][ordinal];
    let target = run.states.get(edge.target.index());
    steps.push(if let Some(key) = &edge.label {
        TemporalStep::Named(Edge {
            action: key.action,
            name: bound.template.actions[key.action].name.clone(),
            bindings: key.bindings.clone(),
            target,
        })
    } else {
        TemporalStep::Stutter(target)
    });
    Ok(edge.target.index())
}

struct Paths {
    from_root: PathTable<(usize, usize)>,
    to_root: PathTable<usize>,
}

impl Paths {
    fn new(
        graph: &Graph,
        members: &super::members::Members,
        root: usize,
        meter: &Meter,
        mode: crate::StorageMode,
    ) -> Result<Self, Diagnostic> {
        // Two rooted trees let every selected witness waypoint be connected
        // without running an additional graph search per obligation.
        let mut from_root = PathTable::new(graph.outgoing.len(), mode);
        let mut queue = VecDeque::from([root]);
        while let Some(source) = queue.pop_front() {
            meter.charge()?;
            for (ordinal, link) in graph.outgoing[source].iter().enumerate() {
                meter.charge()?;
                if link.target.index() != root
                    && members.contains(&link.target.index())
                    && from_root.insert(link.target.index(), (source, ordinal))
                {
                    queue.push_back(link.target.index());
                }
            }
        }
        let mut to_root = PathTable::new(graph.outgoing.len(), mode);
        let mut queue = VecDeque::from([root]);
        while let Some(target) = queue.pop_front() {
            meter.charge()?;
            for &(source, ordinal) in &graph.incoming[target] {
                meter.charge()?;
                if source != root && members.contains(&source) && to_root.insert(source, ordinal) {
                    queue.push_back(source);
                }
            }
        }
        Ok(Self { from_root, to_root })
    }
}

#[cfg(test)]
mod tests;
