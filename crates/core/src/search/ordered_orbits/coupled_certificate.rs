//! Compositional proof for a coupled transposition, with bounded typed
//! enumeration of subexpressions such as flattened variant constructors.
use std::ops::ControlFlow;

use super::certified::{fixed_map, queue};
use super::equivariance::{Image, bounded_arguments, coupled_input, reduce};
use super::{OrderedAtomSwap, checked_size, rename_value, rename_values, words};
use crate::budget::StaticTypeBudget;
use crate::domain::axis_widths;
use crate::expression::{Context, Current, dependencies::current_slots};
use crate::search::{
    Bound, CheckedTemplate, ProjectionCutoff, ProjectionOutcome, ProjectionReport, Query, Stats,
    Step, Verdict, VisitOutcome,
    execution::total::Analysis,
    reduction::{DependencyPlan, certified_slots},
    tuple, visit_assignments,
};
use crate::{Diagnostic, Expr, Meter, Sort, Value, ValueRef};

const MAX_INPUTS: usize = 256;
const MAX_WALK: usize = 65_536;
const MAX_DEPTH: usize = 32;

impl CheckedTemplate {
    /// Prove a bounded total fragment before exploring coupled representatives.
    /// The certificate works on the checked IR and does not visit reachable states.
    pub fn study_fixed_certified_coupled_safety(
        &self,
        query: &Query,
        exchanges: &[OrderedAtomSwap<'_>],
        meter: &Meter,
    ) -> ProjectionReport {
        self.study_coupled_safety(query, exchanges, meter, false)
    }

    /// Require both an ordered symmetry certificate and a dependency
    /// projection for the same fixed safety query.
    pub fn study_fixed_projected_coupled_safety(
        &self,
        query: &Query,
        exchanges: &[OrderedAtomSwap<'_>],
        meter: &Meter,
    ) -> ProjectionReport {
        self.study_coupled_safety(query, exchanges, meter, true)
    }

    fn study_coupled_safety(
        &self,
        query: &Query,
        exchanges: &[OrderedAtomSwap<'_>],
        meter: &Meter,
        project: bool,
    ) -> ProjectionReport {
        let plan = (|| {
            let Query::Invariant(property) = query else {
                return Err(Diagnostic::InvalidRead);
            };
            let (image, constants) = coupled_input(self, exchanges, meter)?;
            let bound = self.bind(&constants);
            match bound.preflight_fixed(query, meter) {
                Ok(true) => {}
                Ok(false) => {
                    return Ok(planning_report(
                        meter,
                        ProjectionOutcome::Checked(Verdict::NoInstance),
                    ));
                }
                Err(verdict) => {
                    return Ok(planning_report(meter, ProjectionOutcome::Checked(verdict)));
                }
            }
            let certificate = Certificate {
                bound: &bound,
                image: &image,
                meter,
            };
            certificate.prove(property)?;
            let selected = if project {
                match certified_slots(self, property, &constants, meter)? {
                    DependencyPlan::Certified(slots) => Some(slots),
                    DependencyPlan::Unsupported => return Err(Diagnostic::InvalidRead),
                    DependencyPlan::AnalysisLimit => return Ok(dependency_analysis_cutoff(meter)),
                }
            } else {
                None
            };
            let argument_nodes = bounded_arguments(self, meter)?;
            Ok(reduce(
                &bound,
                query,
                meter,
                &image,
                argument_nodes,
                selected.as_ref(),
            ))
        })();
        plan.unwrap_or_else(|diagnostic| {
            let outcome = if diagnostic == Diagnostic::WorkLimit {
                ProjectionOutcome::Checked(Verdict::Cutoff)
            } else {
                ProjectionOutcome::Unsupported
            };
            planning_report(meter, outcome)
        })
    }
}

pub(super) fn dependency_analysis_cutoff(meter: &Meter) -> ProjectionReport {
    let mut report = planning_report(meter, ProjectionOutcome::Checked(Verdict::Cutoff));
    report.cutoff = Some(ProjectionCutoff::DependencyAnalysis);
    report
}

pub(super) fn planning_report(meter: &Meter, outcome: ProjectionOutcome) -> ProjectionReport {
    ProjectionReport {
        cutoff: (outcome == ProjectionOutcome::Checked(Verdict::Cutoff))
            .then_some(ProjectionCutoff::Planning),
        outcome,
        stats: Stats {
            work: meter.work(),
            ..Stats::default()
        },
        analysis_work: meter.work(),
        replay_work: 0,
        binding_counts: None,
        binding_execution: None,
        cache_execution: None,
    }
}

pub(super) struct Certificate<'a> {
    pub(super) bound: &'a Bound<'a>,
    pub(super) image: &'a Image<'a>,
    pub(super) meter: &'a Meter,
}

impl Certificate<'_> {
    pub(super) fn prove(&self, property: &Expr) -> Result<(), Diagnostic> {
        let template = self.bound.template;
        template.variables.iter().try_fold(0, |size, sort| {
            words(sort, self.meter, 0)?;
            checked_size(
                size,
                sort.maximum_value_nodes().ok_or(Diagnostic::StateLimit)?,
            )
        })?;
        for (sort, value) in template
            .static_part
            .sorts
            .iter()
            .zip(self.bound.constants.iter())
        {
            if !self.fixed_value(sort, value)? {
                return Err(Diagnostic::InvalidRead);
            }
        }
        let typing = StaticTypeBudget::new();
        let mut context = Context {
            constants: &template.static_part.sorts,
            current: Current::Slice(&template.variables),
            next: &[],
            bindings: Vec::new(),
            scope: Default::default(),
            meter: Some(self.meter),
            typing: Some(&typing),
            runtime: Default::default(),
            storage: None,
        };
        let mut total = Analysis::new_for_audit(self.meter);
        self.check(&template.init, &mut context, &mut total)?;
        self.check(property, &mut context, &mut total)?;
        total.begin_action_analysis();
        for action in &template.actions {
            self.meter.charge()?;
            let Step::Update { guard, writes } = &action.step else {
                return Err(Diagnostic::InvalidRead);
            };
            for sort in &action.parameters {
                words(sort, self.meter, 0)?;
                sort.maximum_value_nodes().ok_or(Diagnostic::StateLimit)?;
            }
            context.bindings.clone_from(&action.parameters);
            self.check(guard, &mut context, &mut total)?;
            for (_, expression) in writes {
                queue::certify_write(expression, guard, template, self.meter, |value| {
                    self.check(value, &mut context, &mut total)
                })?;
            }
        }
        Ok(())
    }

    fn fixed_value(&self, sort: &Sort, value: &Value) -> Result<bool, Diagnostic> {
        if let (Sort::Map(key, item), ValueRef::Map(map)) = (sort, value.kind()) {
            fixed_map::check_shape(sort, key, item, self.meter)?;
            return fixed_map::preserved(map, self.meter, |entry| self.rename(entry));
        }
        if *sort != Sort::Nat {
            words(sort, self.meter, 0)?;
        }
        Ok(&self.rename(value)? == value)
    }

    fn check(
        &self,
        expression: &Expr,
        context: &mut Context<'_, Sort>,
        total: &mut Analysis<'_>,
    ) -> Result<(), Diagnostic> {
        if total.prove(expression, context).is_none() {
            return Err(if total.work_limited() {
                Diagnostic::WorkLimit
            } else {
                Diagnostic::InvalidRead
            });
        }
        self.equivariant(expression, context, 0)?
            .then_some(())
            .ok_or(Diagnostic::InvalidRead)
    }

    fn equivariant(
        &self,
        expr: &Expr,
        context: &mut Context<'_, Sort>,
        depth: usize,
    ) -> Result<bool, Diagnostic> {
        self.meter.charge()?;
        if depth == MAX_DEPTH {
            return Ok(false);
        }
        // Failure of a compositional rule may still admit an exact finite
        // check for this subexpression's complete read and binding domain.
        if self.compositional(expr, context, depth + 1)? {
            return Ok(true);
        }
        self.finite(expr, &context.bindings)
    }

    fn compositional(
        &self,
        expr: &Expr,
        context: &mut Context<'_, Sort>,
        depth: usize,
    ) -> Result<bool, Diagnostic> {
        use Expr::*;
        match expr {
            Literal(sort, value) => match self.fixed_value(sort, value) {
                Ok(preserved) => Ok(preserved),
                Err(Diagnostic::InvalidRead) => Ok(false),
                Err(error) => Err(error),
            },
            Read(_) => Ok(true),
            Not(arg) | Field(arg, _) | Length(arg) | QueueHasRoom(arg, _) => {
                self.equivariant(arg, context, depth)
            }
            Eq(a, b) | Less(a, b) | Contains(a, b) | Get(a, b) => {
                self.all([a.as_ref(), b.as_ref()], context, depth)
            }
            If(a, b, c) | QueueCanTake(a, b, c) => {
                self.all([a.as_ref(), b.as_ref(), c.as_ref()], context, depth)
            }
            And(parts) | Or(parts) | Record(parts) | MakeSeq(_, _, parts) | MakeSet(_, parts) => {
                self.all(parts, context, depth)
            }
            All(sort @ (Sort::Bool | Sort::Atom { .. }), body)
            | Any(sort @ (Sort::Bool | Sort::Atom { .. }), body) => {
                context.bindings.push(sort.clone());
                let result = self.equivariant(body, context, depth);
                context.bindings.pop();
                result
            }
            Call(arguments, body) => {
                if !self.all(arguments, context, depth)? {
                    return Ok(false);
                }
                let frame = arguments
                    .iter()
                    .map(|arg| arg.sort(context))
                    .collect::<Result<Vec<_>, _>>()?;
                let caller = std::mem::replace(&mut context.bindings, frame);
                let result = self.equivariant(body, context, depth);
                context.bindings = caller;
                result
            }
            _ => Ok(false),
        }
    }

    fn all<'expr>(
        &self,
        parts: impl IntoIterator<Item = &'expr Expr>,
        context: &mut Context<'_, Sort>,
        depth: usize,
    ) -> Result<bool, Diagnostic> {
        for part in parts {
            if !self.equivariant(part, context, depth)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn finite(&self, expr: &Expr, bindings: &[Sort]) -> Result<bool, Diagnostic> {
        let limit = self.meter.remaining_capped(MAX_WALK);
        let mut remaining = limit;
        let slots = current_slots(expr, &mut remaining);
        if !self.meter.try_charge((limit - remaining) as u64) {
            return Err(Diagnostic::WorkLimit);
        }
        let slots = slots?;
        let template = self.bound.template;
        let mut sorts = Vec::new();
        for slot in &slots {
            self.meter.charge()?;
            sorts.push(template.variables[*slot].clone());
        }
        for sort in bindings {
            self.meter.charge()?;
            sorts.push(sort.clone());
        }
        let widths = axis_widths(&sorts)?;
        if widths
            .iter()
            .try_fold(1usize, |count, &width| count.checked_mul(width))
            .is_none_or(|count| count > MAX_INPUTS)
        {
            return Ok(false);
        }
        let result = visit_assignments(
            &widths,
            None,
            |ordinals, _| -> Result<ControlFlow<()>, Diagnostic> {
                self.meter.charge()?;
                let values = tuple(&sorts, ordinals, self.meter, &self.bound.storage)?;
                let (current, values) = values.split_at(slots.len());
                if self.commutes(expr, &slots, current, values, bindings)? {
                    Ok(ControlFlow::Continue(()))
                } else {
                    Ok(ControlFlow::Break(()))
                }
            },
        )?;
        match result.outcome {
            VisitOutcome::Exhausted => Ok(true),
            VisitOutcome::Stopped(()) => Ok(false),
            VisitOutcome::Cutoff => Err(Diagnostic::WorkLimit),
        }
    }

    fn commutes(
        &self,
        expr: &Expr,
        slots: &std::collections::BTreeSet<usize>,
        values: &[Value],
        arguments: &[Value],
        sorts: &[Sort],
    ) -> Result<bool, Diagnostic> {
        let slots_len = self.bound.template.variables.len();
        if !self.meter.try_charge(slots_len as u64) {
            return Err(Diagnostic::WorkLimit);
        }
        // The dependency walk covers all current reads, including eager
        // arguments and helper calls. Unread slots are never evaluated.
        let mut state = vec![Value::Bool(false); slots_len];
        for (&slot, value) in slots.iter().zip(values) {
            state[slot] = value.clone();
        }
        let original = expr.eval(
            &mut self
                .bound
                .context(&state, &[], arguments, Some(self.meter))
                .with_binding_sorts(sorts),
        )?;
        let expected = match self.rename(&original) {
            Ok(value) => value,
            Err(Diagnostic::InvalidRead) => return Ok(false),
            Err(error) => return Err(error),
        };
        let rename = |sort: &str, ordinal| self.ordinal(sort, ordinal);
        let renamed = rename_values(&state, self.meter, &rename)?;
        let renamed_args = rename_values(arguments, self.meter, &rename)?;
        let actual = expr.eval(
            &mut self
                .bound
                .context(&renamed, &[], &renamed_args, Some(self.meter))
                .with_binding_sorts(sorts),
        )?;
        Ok(actual == expected)
    }

    fn ordinal(&self, sort: &str, ordinal: usize) -> usize {
        self.image.get(&(sort, ordinal)).copied().unwrap_or(ordinal)
    }

    fn rename(&self, value: &Value) -> Result<Value, Diagnostic> {
        if matches!(value.kind(), ValueRef::Nat(_)) {
            self.meter.charge()?;
            return Ok(value.clone());
        }
        rename_value(value, self.meter, &|sort, ordinal| {
            self.ordinal(sort, ordinal)
        })
    }
}

#[cfg(all(test, not(feature = "branch-observation-study")))]
mod tests {
    use super::*;
    use crate::{Read, Template};

    #[test]
    fn natural_length_bound_does_not_enumerate_the_queue_domain() {
        let sort = Sort::Atom {
            name: "Request".into(),
            size: 7,
        };
        let queue = Expr::Read(Read::Current(0));
        let template = Template {
            constants: vec![],
            variables: vec![Sort::Seq(Box::new(sort.clone()), 3)],
            facts: vec![],
            init: Expr::Eq(
                Box::new(queue.clone()),
                Box::new(Expr::MakeSeq(sort, 3, vec![])),
            ),
            actions: vec![],
        }
        .check()
        .unwrap();
        let property = Query::Invariant(Expr::Less(
            Box::new(Expr::Length(Box::new(queue))),
            Box::new(Expr::Literal(Sort::Nat, Value::Nat(4))),
        ));
        let report = template.study_fixed_certified_coupled_safety(
            &property,
            &[OrderedAtomSwap {
                sort: "Request",
                first: 0,
                second: 1,
            }],
            &Meter::new(Some(100_000)),
        );
        assert_eq!(report.outcome, ProjectionOutcome::Checked(Verdict::Holds));
        assert_eq!(report.stats.states, 1);
    }
}
