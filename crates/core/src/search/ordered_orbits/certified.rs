//! Admission-only safety reduction for the certified ordered fragment.
use super::{MAX_DEPTH, OrderedAtomPartition, OrderedOrbitPlan, words};
use crate::expression::{Context, Current};
use crate::search::{
    CheckedModel, CheckedTemplate, ProjectionCutoff, ProjectionOutcome, ProjectionReport, Query,
    Stats, Step, Verdict, evaluation, execution::total::Analysis,
};
use crate::{Diagnostic, Expr, Meter, Sort, Value, ValueRef};

pub(super) mod fixed_map;
pub(super) mod queue;

impl CheckedModel {
    /// Explore a fixed invariant using only partitions proved equivariant
    /// for the admitted typed fragment. A failure requires ordinary replay.
    pub fn study_certified_ordered_safety(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        limit: u64,
    ) -> ProjectionReport {
        self.template
            .study_ordered_safety(query, partitions, limit, Some(&self.constants))
    }
}

impl CheckedTemplate {
    /// Study ordered symmetry with the model's fixed configuration.
    pub fn study_fixed_ordered_safety(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        limit: u64,
    ) -> ProjectionReport {
        self.study_ordered_safety(query, partitions, limit, None)
    }

    fn study_ordered_safety(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        limit: u64,
        known_constants: Option<&[Value]>,
    ) -> ProjectionReport {
        let meter = Meter::new(Some(limit));
        let mut report = ProjectionReport {
            outcome: ProjectionOutcome::Unsupported,
            stats: Stats::default(),
            analysis_work: 0,
            replay_work: 0,
            binding_counts: None,
            binding_execution: None,
            cache_execution: None,
            cutoff: None,
        };
        let Query::Invariant(predicate) = query else {
            return report;
        };
        if cfg!(feature = "branch-observation-study") {
            return report;
        }
        let fixed;
        let constants = if let Some(constants) = known_constants {
            constants
        } else {
            let mut values = Vec::new();
            for value in &self.static_part.fixed {
                if meter.charge().is_err() {
                    report.outcome = ProjectionOutcome::Checked(Verdict::Cutoff);
                    report.cutoff = Some(ProjectionCutoff::Planning);
                    report.stats.work = meter.work();
                    return report;
                }
                let Some(value) = value else {
                    report.stats.work = meter.work();
                    return report;
                };
                if let Err(error) = value.account_nodes(&mut 0, Some(&meter)) {
                    report.cutoff =
                        (error == Diagnostic::WorkLimit).then_some(ProjectionCutoff::Planning);
                    report.outcome = ProjectionOutcome::Checked(evaluation(error));
                    report.stats.work = meter.work();
                    return report;
                }
                values.push(value.clone());
            }
            fixed = values;
            &fixed
        };
        let bound = self.bind(constants);
        match bound.preflight_fixed(query, &meter) {
            Ok(true) => {}
            Ok(false) => {
                report.outcome = ProjectionOutcome::Checked(Verdict::NoInstance);
                report.stats.work = meter.work();
                return report;
            }
            Err(verdict) => {
                report.cutoff = (verdict == Verdict::Cutoff).then_some(ProjectionCutoff::Planning);
                report.outcome = ProjectionOutcome::Checked(verdict);
                report.stats.work = meter.work();
                return report;
            }
        }
        let before = meter.work();
        let plan = self
            .ordered_orbit_plan(partitions, &meter)
            .and_then(|plan| {
                let argument_nodes = certify(self, constants, predicate, &plan, &meter)?;
                Ok((plan, argument_nodes))
            });
        report.analysis_work = meter.work() - before;

        let (plan, argument_nodes) = match plan {
            Ok(certified) => certified,
            Err(error) => {
                report.stats.work = meter.work();
                if error == Diagnostic::WorkLimit {
                    report.outcome = ProjectionOutcome::Checked(Verdict::Cutoff);
                    report.cutoff = Some(ProjectionCutoff::Planning);
                }
                return report;
            }
        };
        super::traversal::run(
            &bound,
            query,
            &meter,
            report.analysis_work,
            argument_nodes,
            |state, meter| {
                let key = plan.key(state, meter)?;
                let words = key.0.len();
                Ok((key, words))
            },
        )
    }
}

fn certify(
    template: &CheckedTemplate,
    constants: &[Value],
    property: &Expr,
    plan: &OrderedOrbitPlan<'_>,
    meter: &Meter,
) -> Result<usize, Diagnostic> {
    let mut cx = Context {
        constants: &template.static_part.sorts,
        current: Current::Slice(&template.variables),
        next: &[],
        bindings: Vec::new(),
        scope: Default::default(),
        meter: Some(meter),
        typing: None,
        runtime: Default::default(),
        storage: None,
    };
    for (sort, value) in cx.constants.iter().zip(constants) {
        fixed_literal(sort, value, plan, meter)?;
    }
    let mut total = Analysis::new_for_audit(meter);
    check(&template.init, plan, &mut total, &mut cx, meter)?;
    check(property, plan, &mut total, &mut cx, meter)?;
    total.begin_action_analysis();
    let mut argument_nodes = 0;
    for action in &template.actions {
        meter.charge()?;
        let Step::Update { guard, writes } = &action.step else {
            return Err(Diagnostic::InvalidRead);
        };
        let mut nodes = 0;
        for sort in &action.parameters {
            words(sort, meter, 0)?;
            nodes = super::checked_size(
                nodes,
                sort.maximum_value_nodes().ok_or(Diagnostic::StateLimit)?,
            )?;
        }
        argument_nodes = argument_nodes.max(nodes);
        cx.bindings.clone_from(&action.parameters);
        check(guard, plan, &mut total, &mut cx, meter)?;
        for (_, output) in writes {
            queue::certify_write(output, guard, template, meter, |value| {
                check(value, plan, &mut total, &mut cx, meter)
            })?;
        }
    }
    Ok(argument_nodes)
}

fn check(
    expression: &Expr,
    plan: &OrderedOrbitPlan<'_>,
    total: &mut Analysis<'_>,
    cx: &mut Context<'_, Sort>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    equivariant(expression, plan, meter, 0)?;
    if total.prove(expression, cx).is_none() {
        return Err(if total.work_limited() {
            Diagnostic::WorkLimit
        } else {
            Diagnostic::InvalidRead
        });
    }
    Ok(())
}

fn fixed_literal(
    sort: &Sort,
    value: &Value,
    plan: &OrderedOrbitPlan<'_>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    match (sort, value.kind()) {
        (Sort::Map(key, item), ValueRef::Map(map)) => {
            fixed_map::certify(sort, key, item, map, plan, meter)
        }
        _ => {
            if *sort != Sort::Nat {
                words(sort, meter, 0)?;
            }
            fixed_value(value, plan, meter)
        }
    }
}

fn fixed_value(
    value: &Value,
    plan: &OrderedOrbitPlan<'_>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    meter.charge()?;
    match value.kind() {
        ValueRef::Atom(sort, ordinal) => {
            if let Some(axis) = plan.axes.get(sort) {
                let class = *axis.class.get(ordinal).ok_or(Diagnostic::InvalidLiteral)?;
                if axis.choices[class].len() != 1 {
                    return Err(Diagnostic::InvalidRead);
                }
            }
            Ok(())
        }
        ValueRef::Record(fields) | ValueRef::Seq(fields) => fields
            .iter()
            .try_for_each(|value| fixed_value(value, plan, meter)),
        ValueRef::Bool(_) | ValueRef::Nat(_) => Ok(()),
        _ => Err(Diagnostic::InvalidRead),
    }
}

fn equivariant(
    expr: &Expr,
    plan: &OrderedOrbitPlan<'_>,
    meter: &Meter,
    depth: usize,
) -> Result<(), Diagnostic> {
    meter.charge()?;
    if depth == MAX_DEPTH {
        return Err(Diagnostic::InvalidRead);
    }
    use Expr::*;
    let visit = |arg| equivariant(arg, plan, meter, depth + 1);
    match expr {
        Literal(sort, value) => fixed_literal(sort, value, plan, meter),
        Read(_) => Ok(()),
        Not(arg) | Field(arg, _) | Length(arg) | QueueHasRoom(arg, _) => visit(arg),
        Eq(a, b) | Less(a, b) | Contains(a, b) | Get(a, b) => {
            visit(a)?;
            visit(b)
        }
        If(a, b, c) | QueueCanTake(a, b, c) => {
            visit(a)?;
            visit(b)?;
            visit(c)
        }
        And(parts) | Or(parts) | Record(parts) => parts.iter().try_for_each(visit),
        MakeSeq(item, _, parts) => {
            words(item, meter, 0)?;
            parts.iter().try_for_each(visit)
        }
        All(Sort::Bool | Sort::Atom { .. }, body) | Any(Sort::Bool | Sort::Atom { .. }, body) => {
            visit(body)
        }
        Call(arguments, body) => {
            arguments.iter().try_for_each(visit)?;
            visit(body)
        }
        _ => Err(Diagnostic::InvalidRead),
    }
}

#[cfg(all(test, not(feature = "branch-observation-study")))]
mod tests;
