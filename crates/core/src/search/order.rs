//! Product traversal for a pinned action-order safety check.
use std::borrow::Borrow;
use std::collections::HashMap;
use std::ops::ControlFlow;

use super::replay::typed;
use super::{
    Bound, CheckedTemplate, Edge, GroundAction, InstanceReport, Query, ReplayError, ReplayFailure,
    Run, State, Step, Verdict, Witness, evaluation, invalid,
};
use crate::{Diagnostic, Expr, Meter, Value};

/// The identity of one named update after grounding its parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroundedUpdate {
    pub action: usize,
    pub bindings: Vec<Value>,
}

/// The three distinct grounded updates observed by the order check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionOrder {
    pub signal: GroundedUpdate,
    pub restart: GroundedUpdate,
    pub timer: GroundedUpdate,
}

/// Zero-based edge indices in a finite timer-first witness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderFailureSteps {
    pub signal: usize,
    pub timer: usize,
}

#[derive(Clone, Copy)]
struct Position {
    pending: Option<usize>,
    ordinal: usize,
}

impl GroundedUpdate {
    fn matches(&self, edge: &Edge) -> bool {
        self.action == edge.action && self.bindings == edge.bindings
    }
}

impl ActionOrder {
    fn check(&self, template: &CheckedTemplate, meter: &Meter) -> Result<(), Diagnostic> {
        for selected in [&self.signal, &self.restart, &self.timer] {
            meter.charge()?;
            let Some(action) = template.actions.get(selected.action) else {
                return Err(Diagnostic::InvalidLiteral);
            };
            if !matches!(action.step, Step::Update { .. })
                || !typed(&action.parameters, &selected.bindings, Some(meter))?
            {
                return Err(Diagnostic::InvalidLiteral);
            }
        }
        if self.signal == self.restart || self.signal == self.timer || self.restart == self.timer {
            return Err(Diagnostic::InvalidLiteral);
        }
        Ok(())
    }

    fn observe(
        &self,
        bound: &Bound<'_>,
        trigger: &Expr,
        source: &State,
        edge: &Edge,
        position: Position,
        meter: &Meter,
    ) -> Result<ControlFlow<OrderFailureSteps, Option<usize>>, Diagnostic> {
        meter.charge()?;
        if let Some(signal) = position.pending {
            if self.timer.matches(edge) {
                return Ok(ControlFlow::Break(OrderFailureSteps {
                    signal,
                    timer: position.ordinal,
                }));
            }
            return Ok(ControlFlow::Continue(
                (!self.restart.matches(edge)).then_some(signal),
            ));
        }
        let starts_demand = self.signal.matches(edge)
            && trigger.predicate(&mut bound.context(source, &[], &[], Some(meter)))?;
        Ok(ControlFlow::Continue(
            starts_demand.then_some(position.ordinal),
        ))
    }
}

#[derive(Default)]
struct Product {
    seen: HashMap<(usize, bool), usize>,
    nodes: Vec<Node>,
}

struct Node {
    state: usize,
    pending: Option<usize>,
    depth: usize,
    parent: Option<(usize, std::rc::Rc<GroundAction>)>,
}

impl Product {
    fn insert(
        &mut self,
        run: &mut Run<'_>,
        target: &State,
        pending: Option<usize>,
        incoming: Option<(usize, GroundAction)>,
    ) -> Result<(), Diagnostic> {
        let row = run.states.row(target)?;
        let state = run.states.insert(row)?;
        let key = (state, pending.is_some());
        if let std::collections::hash_map::Entry::Vacant(entry) = self.seen.entry(key) {
            if u32::try_from(self.nodes.len()).is_err() {
                return Err(Diagnostic::StateLimit);
            }
            entry.insert(self.nodes.len());
            let depth = incoming
                .as_ref()
                .map_or(0, |(parent, _)| self.nodes[*parent].depth + 1);
            let parent = incoming
                .map(|(parent, action)| (parent, run.ground(action.action, action.bindings)));
            self.nodes.push(Node {
                state,
                pending,
                depth,
                parent,
            });
        }
        Ok(())
    }

    fn witness(
        &self,
        run: &Run<'_>,
        mut index: usize,
        terminal: Edge,
        bound: &Bound<'_>,
    ) -> Witness {
        let mut edges = vec![terminal];
        while let Some((parent, action)) = &self.nodes[index].parent {
            edges.push(Edge {
                action: action.action,
                name: bound.template.actions[action.action].name.clone(),
                bindings: action.bindings.clone(),
                target: run.states.get(self.nodes[index].state),
            });
            index = *parent;
        }
        edges.reverse();
        Witness {
            initial: run.states.get(self.nodes[index].state),
            edges,
        }
    }

    fn search(
        &mut self,
        bound: &Bound<'_>,
        run: &mut Run<'_>,
        trigger: &Expr,
        order: &ActionOrder,
        failure: &mut Option<OrderFailureSteps>,
    ) -> Result<Verdict, Verdict> {
        let _: ControlFlow<()> = bound
            .visit_initial(run.meter, |state| {
                run.initialized = true;
                self.insert(run, &state, None, None)?;
                Ok(ControlFlow::Continue(()))
            })
            .map_err(evaluation)?;
        if self.nodes.is_empty() {
            return Ok(Verdict::NoInitialState);
        }
        let mut index = 0;
        while index < self.nodes.len() {
            let node = &self.nodes[index];
            let source = run.states.get(node.state);
            let position = Position {
                pending: node.pending,
                ordinal: node.depth,
            };
            let stopped = bound
                .visit_named(&source, run, |run, edge| {
                    match order.observe(bound, trigger, &source, &edge, position, run.meter)? {
                        ControlFlow::Break(steps) => Ok(ControlFlow::Break((steps, edge))),
                        ControlFlow::Continue(next) => {
                            // Keep the edge until a new product node needs a predecessor.
                            let Edge {
                                action,
                                bindings,
                                target,
                                ..
                            } = edge;
                            self.insert(
                                run,
                                &target,
                                next,
                                Some((index, GroundAction { action, bindings })),
                            )?;
                            Ok(ControlFlow::Continue(()))
                        }
                    }
                })
                .map_err(evaluation)?;
            if let ControlFlow::Break((steps, edge)) = stopped {
                *failure = Some(steps);
                return Ok(Verdict::Violation(self.witness(run, index, edge, bound)));
            }
            index += 1;
        }
        Ok(Verdict::Holds)
    }
}

impl CheckedTemplate {
    /// Search one pinned instance with a state predicate identifying qualifying
    /// signals. `trigger` is represented as an invariant for state typing and
    /// exhaustion semantics. Reported states count discovered product nodes.
    pub fn run_action_order_pinned(
        &self,
        trigger: &Query,
        order: &ActionOrder,
        constants: &[Value],
        meter: &Meter,
    ) -> (InstanceReport, Option<OrderFailureSteps>) {
        let mut product = Product::default();
        let mut failure = None;
        let mut report = self.run_with(trigger, Some(constants), meter, |bound, run| {
            let Query::Invariant(predicate) = trigger else {
                return Err(invalid(Diagnostic::InvalidLiteral));
            };
            order.check(self, meter).map_err(invalid)?;
            product.search(bound, run, predicate, order, &mut failure)
        });
        report.stats.states = product.nodes.len();
        (report, failure)
    }

    /// Recheck a supplied path and require its final named edge to incur the
    /// timer-first failure under this exact monitor and return its indices.
    pub fn validate_action_order_pinned_path<T: Borrow<Edge>, E>(
        &self,
        trigger: &Query,
        order: &ActionOrder,
        constants: &[Value],
        initial: &State,
        edges: impl IntoIterator<Item = Result<T, E>>,
        meter: &Meter,
    ) -> Result<OrderFailureSteps, ReplayFailure<E>> {
        let Query::Invariant(predicate) = trigger else {
            return Err(ReplayError::InvalidQuery(Diagnostic::InvalidLiteral).into());
        };
        self.static_part
            .validate_pin(constants, meter)
            .map_err(|error| {
                if error == Diagnostic::InvalidPinnedConstants {
                    ReplayError::BadInstance
                } else {
                    ReplayError::from(error)
                }
            })?;
        order.check(self, meter).map_err(|error| {
            if error == Diagnostic::WorkLimit {
                ReplayError::Cutoff
            } else {
                ReplayError::InvalidQuery(error)
            }
        })?;
        let bound = self.bind(constants);
        bound.replay_initial(trigger, initial, meter)?;
        let mut previous: Option<T> = None;
        let mut pending = None;
        let mut edges = edges.into_iter().enumerate().peekable();
        while let Some((ordinal, edge)) = edges.next() {
            let edge = edge.map_err(ReplayFailure::Decode)?;
            let source = previous
                .as_ref()
                .map_or(initial, |edge| &edge.borrow().target);
            if !bound
                .allows_metered(source, edge.borrow(), Some(meter))
                .map_err(ReplayError::from)?
            {
                return Err(ReplayError::BadEdge(ordinal).into());
            }
            match order
                .observe(
                    &bound,
                    predicate,
                    source,
                    edge.borrow(),
                    Position { pending, ordinal },
                    meter,
                )
                .map_err(ReplayError::from)?
            {
                ControlFlow::Continue(next) => pending = next,
                ControlFlow::Break(observed) => {
                    return if edges.peek().is_none() {
                        Ok(observed)
                    } else {
                        Err(ReplayError::BadEndpoint.into())
                    };
                }
            }
            previous = Some(edge);
        }
        Err(ReplayError::BadEndpoint.into())
    }
}
