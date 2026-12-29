//! Count selected named operations along finite paths to the first response.

use std::collections::{BTreeSet, VecDeque};

use super::{
    Diagnostic, Meter, PinnedResponse, Run,
    graph::{Graph, Link},
    members::Members,
    scc::topological_components,
    witness::Suffix,
};
use crate::search::ReplayError;

/// Operation counts over the finite paths that discharge a grounded response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseOperationCost {
    NoTrigger,
    NoDischarge,
    Discharges {
        minimum: u64,
        maximum: MaximumResponseCost,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MaximumResponseCost {
    Finite(u64),
    Unbounded,
}

impl MaximumResponseCost {
    fn plus(self, work: u64) -> Self {
        match self {
            Self::Finite(total) => Self::Finite(total + work),
            Self::Unbounded => Self::Unbounded,
        }
    }
}

impl PinnedResponse<'_> {
    /// Count occurrences of the selected action definitions from any reachable
    /// trigger to its first response. Each matching grounded edge costs one,
    /// including named self-loops. An implicit stutter costs zero.
    ///
    /// The edge entering the trigger is outside the measurement. The edge
    /// entering the response is included. Only paths that eventually discharge
    /// contribute to the extrema. A complete graph and response scan are
    /// required. This finite-path measurement does not apply fairness rules.
    pub fn operation_cost(
        &self,
        actions: &[usize],
        meter: &Meter,
    ) -> Result<ResponseOperationCost, ReplayError> {
        let mut counted = BTreeSet::new();
        for &action in actions {
            meter.charge()?;
            if action >= self.bound.template.actions.len() {
                return Err(ReplayError::InvalidQuery(Diagnostic::InvalidRead));
            }
            counted.insert(action);
        }
        self.bound.template.execution.charge(meter)?;
        let mut run = Run::new(meter);
        let graph = Graph::build(&self.bound, &mut run)?;
        if !run.initialized {
            return Err(ReplayError::NoInitialState);
        }

        let mut seeds = VecDeque::new();
        let mut immediate = false;
        let suffix = Suffix::build(
            &self.bound,
            &run.graph_search(),
            &graph,
            self.response,
            self.grounding,
            |triggers, pending| {
                seeds.clone_from(pending);
                immediate = triggers > pending.len();
            },
        )?;
        if seeds.is_empty() {
            return Ok(if immediate {
                ResponseOperationCost::Discharges {
                    minimum: 0,
                    maximum: MaximumResponseCost::Finite(0),
                }
            } else {
                ResponseOperationCost::NoTrigger
            });
        }

        let minimum = if immediate {
            Some(0)
        } else {
            minimum_cost(&graph, &suffix, &seeds, &counted, meter)?
        };
        let Some(minimum) = minimum else {
            return Ok(ResponseOperationCost::NoDischarge);
        };

        let mode = self.bound.storage.temporal_storage_mode();
        let allowed = Members::new(suffix.allowed.iter().copied(), mode);
        let parts = topological_components(
            &graph,
            &allowed,
            meter,
            #[cfg(test)]
            None,
            mode,
        )?;
        let maximum = maximum_cost(&graph, &parts, &seeds, immediate, &counted, meter)?;
        Ok(ResponseOperationCost::Discharges { minimum, maximum })
    }
}

fn weight(edge: &Link, counted: &BTreeSet<usize>) -> u64 {
    u64::from(
        edge.label
            .as_ref()
            .is_some_and(|label| counted.contains(&label.action)),
    )
}

fn minimum_cost(
    graph: &Graph,
    suffix: &Suffix,
    seeds: &VecDeque<usize>,
    counted: &BTreeSet<usize>,
    meter: &Meter,
) -> Result<Option<u64>, Diagnostic> {
    let mut distances = vec![None; graph.outgoing.len()];
    let mut queue = VecDeque::new();
    for &seed in seeds {
        meter.charge()?;
        distances[seed] = Some(0);
        queue.push_back((seed, 0));
    }
    let mut best = None;
    while let Some((source, distance)) = queue.pop_front() {
        meter.charge()?;
        if best.is_some_and(|current| current <= distance) {
            break;
        }
        if distances[source] != Some(distance) {
            continue;
        }
        for edge in &graph.outgoing[source] {
            meter.charge()?;
            let target = edge.target.index();
            let cost = weight(edge, counted);
            let candidate = distance + cost;
            if !suffix.allowed.contains(&target) {
                if best.is_none_or(|current| candidate < current) {
                    best = Some(candidate);
                }
            } else if distances[target].is_none_or(|current| candidate < current) {
                distances[target] = Some(candidate);
                if cost == 0 {
                    queue.push_front((target, candidate));
                } else {
                    queue.push_back((target, candidate));
                }
            }
        }
    }
    Ok(best)
}

fn maximum_cost(
    graph: &Graph,
    parts: &[Members],
    seeds: &VecDeque<usize>,
    immediate: bool,
    counted: &BTreeSet<usize>,
    meter: &Meter,
) -> Result<MaximumResponseCost, Diagnostic> {
    let mut component = vec![None; graph.outgoing.len()];
    for (part, members) in parts.iter().enumerate() {
        for &member in members.iter() {
            meter.charge()?;
            component[member] = Some(part);
        }
    }

    let mut bounds: Vec<Option<MaximumResponseCost>> = vec![None; parts.len()];
    for (part, members) in parts.iter().enumerate().rev() {
        let mut best = None;
        let mut positive_cycle = false;
        for &member in members.iter() {
            meter.charge()?;
            for edge in &graph.outgoing[member] {
                meter.charge()?;
                let cost = weight(edge, counted);
                let downstream = match component[edge.target.index()] {
                    Some(target) if target == part => {
                        positive_cycle |= cost != 0;
                        continue;
                    }
                    Some(target) => bounds[target],
                    None => Some(MaximumResponseCost::Finite(0)),
                };
                best = best.max(downstream.map(|bound| bound.plus(cost)));
            }
        }
        // Every edge inside an SCC lies on a cycle. It can increase the
        // cost of a successful path only if that SCC has an exit to discharge.
        bounds[part] = best.map(|bound| {
            if positive_cycle {
                MaximumResponseCost::Unbounded
            } else {
                bound
            }
        });
    }

    let mut result = immediate.then_some(MaximumResponseCost::Finite(0));
    for &seed in seeds {
        meter.charge()?;
        let part = component[seed].ok_or(Diagnostic::InvalidRead)?;
        result = result.max(bounds[part]);
    }
    result.ok_or(Diagnostic::InvalidRead)
}
