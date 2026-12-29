//! Compare ordered guard-prefix pruning with ordinary named successors.
use std::ops::ControlFlow;
use std::sync::Arc;

use constraint_solver_finite_search::{
    PrunedVisitError, VisitDecision, visit_assignments_with_pruning,
};

use super::{
    Bound, CheckedModel, Edge, State, Step, Successors, Verdict, evaluation, replay::typed, tuple,
    write_target,
};
use crate::expression::dependencies::binding_prefix;
use crate::{Diagnostic, Expr, Meter, Value};

const ANALYSIS_NODE_LIMIT: usize = 65_536;

#[derive(Debug)]
pub struct PrefixSuccessors {
    pub successors: Successors,
    pub candidates_visited: u64,
    pub prefix_rejections: u64,
    pub work: u64,
}

impl CheckedModel {
    /// Experimental one-state successor comparison for guarded updates.
    /// Its work accounts for analysis and pruned visitation separately from
    /// ordinary successors. Branch observation is outside this study.
    pub fn study_prefix_successors(
        &self,
        source: &State,
        limit: u64,
    ) -> Result<Option<PrefixSuccessors>, Verdict> {
        if cfg!(feature = "branch-observation-study") {
            return Ok(None);
        }
        let meter = Meter::new(Some(limit));
        if !typed(&self.template.variables, source, Some(&meter)).map_err(evaluation)? {
            return Err(Verdict::Invalid(Diagnostic::InvalidLiteral));
        }
        self.template.execution.charge(&meter).map_err(evaluation)?;
        self.bound()
            .prefix_successors(source, &meter)
            .map(Some)
            .map_err(evaluation)
    }
}

impl Bound<'_> {
    fn prefix_successors(
        &self,
        source: &State,
        meter: &Meter,
    ) -> Result<PrefixSuccessors, Diagnostic> {
        let mut named = Vec::new();
        let mut remaining = ANALYSIS_NODE_LIMIT;
        let mut candidates_visited: u64 = 0;
        let mut prefix_rejections: u64 = 0;
        for (id, action) in self.template.actions.iter().enumerate() {
            let arity = action.parameters.len();
            if !meter.try_charge((arity as u64).saturating_add(1)) {
                return Err(Diagnostic::WorkLimit);
            }
            let widths = &self.template.parameter_widths[id];
            if widths.contains(&0) {
                continue;
            }
            let mut prefixes = Vec::new();
            let writes = match &action.step {
                Step::Update {
                    guard: Expr::And(parts),
                    writes,
                } if arity > 0 => {
                    let mut prefix = 0;
                    for part in parts {
                        meter.charge()?;
                        let available = (remaining as u64).min(meter.remaining()) as usize;
                        let mut scan_budget = available;
                        let analyzed = binding_prefix(part, arity, &mut prefix, &mut scan_budget);
                        let spent = available - scan_budget;
                        remaining -= spent;
                        if !meter.try_charge(spent as u64) {
                            return Err(Diagnostic::WorkLimit);
                        }
                        analyzed?;
                        prefixes.push(prefix);
                    }
                    Some((parts, writes))
                }
                _ => None,
            };
            let result = visit_assignments_with_pruning(widths, None, |ordinals, _| {
                meter.charge()?;
                let bindings = tuple(&action.parameters, ordinals, meter, &self.storage)?;
                if let Some((parts, writes)) = writes {
                    let mut cx = self
                        .context(source, &[], &bindings, Some(meter))
                        .with_binding_sorts(&action.parameters);
                    // The original conjunction charges before evaluating any part.
                    meter.charge()?;
                    for (part, &prefix) in parts.iter().zip(&prefixes) {
                        if !part.predicate(&mut cx)? {
                            if prefix == arity {
                                return Ok(VisitDecision::<()>::Continue);
                            }
                            // Charge the carry and resets even if this exhausts the product.
                            for _ in 0..=arity {
                                meter.charge()?;
                            }
                            prefix_rejections = prefix_rejections.saturating_add(1);
                            return Ok(VisitDecision::SkipPrefix(prefix));
                        }
                    }
                    // Only the true path reaches evaluation's result accounting.
                    Value::Bool(true).account_nodes(&mut 0, Some(meter))?;
                    let target = write_target(source, writes, &mut cx)?;
                    named.push(Edge {
                        action: id,
                        name: Arc::clone(&action.name),
                        bindings,
                        target,
                    });
                } else {
                    let _ = self.visit_targets(id, source, &bindings, meter, |target| {
                        named.push(Edge {
                            action: id,
                            name: Arc::clone(&action.name),
                            bindings: bindings.clone(),
                            target,
                        });
                        Ok(ControlFlow::<()>::Continue(()))
                    })?;
                }
                Ok(VisitDecision::Continue)
            })
            .map_err(|error| match error {
                PrunedVisitError::Visitor(error) => error,
                PrunedVisitError::InvalidPrefix { .. } => Diagnostic::InvalidRead,
            })?;
            candidates_visited = candidates_visited.saturating_add(result.visited);
        }
        Ok(PrefixSuccessors {
            successors: Successors {
                named,
                stutter: source.clone(),
            },
            candidates_visited,
            prefix_rejections,
            work: meter.work(),
        })
    }
}
