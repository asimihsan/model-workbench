//! Admission-only safety reduction for the certified ordered fragment.
use std::collections::HashSet;
use std::convert::Infallible;

use super::{MAX_DEPTH, OrderedAtomPartition, OrderedOrbitPlan, words};
use crate::expression::{Context, Current};
use crate::search::{
    CheckedModel, ProjectionCutoff, ProjectionOutcome, ProjectionReport, Query, ReplayError,
    ReplayFailure, Run, Stats, Step, Verdict, execution::total::Analysis,
};
use crate::{Diagnostic, Expr, Meter, Read, Sort, Value, ValueRef};

const RETAINED_NODES: usize = 4_194_304;

impl CheckedModel {
    /// Explore a fixed invariant using only partitions proved equivariant
    /// for the admitted typed fragment. A failure requires ordinary replay.
    pub fn study_certified_ordered_safety(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        limit: u64,
    ) -> ProjectionReport {
        let meter = Meter::new(Some(limit));
        let mut report = ProjectionReport {
            outcome: ProjectionOutcome::Unsupported,
            stats: Stats::default(),
            analysis_work: 0,
            replay_work: 0,
            binding_counts: None,
            cutoff: None,
        };
        let Query::Invariant(predicate) = query else {
            return report;
        };
        if cfg!(feature = "branch-observation-study") {
            return report;
        }
        let bound = self.bound();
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
            .template
            .ordered_orbit_plan(partitions, &meter)
            .and_then(|plan| {
                let argument_nodes = certify(self, predicate, &plan, &meter)?;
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
        let mut seen = HashSet::new();
        let mut retained = 0;
        let mut retention_cutoff = false;
        let mut run = Run::new(&meter);
        let result = bound
            .search_with(
                query,
                &mut run,
                |state, meter| {
                    let key = plan.key(state, meter)?;
                    if seen.contains(&key) {
                        return Ok(false);
                    }
                    let mut nodes = key.0.len() + 1;
                    for value in state {
                        let mut field_nodes = 0;
                        value.account_nodes(&mut field_nodes, Some(meter))?;
                        nodes += field_nodes;
                    }
                    // The plan caps the logical argument payload of any retained
                    // parent; include that bound once per representative.
                    let total = retained + nodes + argument_nodes;
                    if total > RETAINED_NODES || seen.try_reserve(1).is_err() {
                        retention_cutoff = true;
                        return Err(Diagnostic::WorkLimit);
                    }
                    retained = total;
                    seen.insert(key);
                    Ok(true)
                },
                None,
            )
            .unwrap_or_else(|verdict| verdict);
        if result == Verdict::Cutoff {
            report.cutoff = Some(if retention_cutoff {
                ProjectionCutoff::Retention
            } else {
                ProjectionCutoff::Traversal
            });
        }
        let before_replay = meter.work();
        report.outcome = if let Verdict::Violation(witness) = &result {
            let _phase = crate::observe::span(crate::observe::Phase::Replay);
            match bound.validate_path(
                query,
                &witness.initial,
                witness.edges.iter().map(Ok::<_, Infallible>),
                &meter,
            ) {
                Ok(()) => ProjectionOutcome::Checked(result),
                Err(ReplayFailure::Validation(ReplayError::Cutoff)) => {
                    report.cutoff = Some(ProjectionCutoff::Replay);
                    ProjectionOutcome::Checked(Verdict::Cutoff)
                }
                Err(ReplayFailure::Validation(error)) => ProjectionOutcome::ReplayRejected(error),
                Err(ReplayFailure::Decode(impossible)) => match impossible {},
            }
        } else {
            ProjectionOutcome::Checked(result)
        };
        report.stats = Stats {
            work: meter.work(),
            states: run.states.len(),
            named_edges: run.stats.named_edges,
        };
        report.replay_work = meter.work() - before_replay;
        report
    }
}

fn certify(
    model: &CheckedModel,
    property: &Expr,
    plan: &OrderedOrbitPlan<'_>,
    meter: &Meter,
) -> Result<usize, Diagnostic> {
    let template = &model.template;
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
    for (sort, value) in cx.constants.iter().zip(&model.constants) {
        words(sort, meter, 0)?;
        fixed_value(value, plan, meter)?;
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
            if let Expr::Append(queue, element, capacity) = output
                && let Expr::Read(Read::Current(slot)) = queue.as_ref()
            {
                room_required(guard, *slot, *capacity, meter, 0)?
                    .then_some(())
                    .ok_or(Diagnostic::InvalidRead)?;
                template.variables[*slot]
                    .maximum_value_nodes()
                    .ok_or(Diagnostic::StateLimit)?;
                check(element, plan, &mut total, &mut cx, meter)?;
            } else {
                check(output, plan, &mut total, &mut cx, meter)?;
            }
        }
    }
    Ok(argument_nodes)
}

// An enabled conjunctive guard establishes spare capacity in the old
// state. Simultaneous writes read that same queue before any write applies.
fn room_required(
    guard: &Expr,
    slot: usize,
    capacity: usize,
    meter: &Meter,
    depth: usize,
) -> Result<bool, Diagnostic> {
    meter.charge()?;
    if depth == MAX_DEPTH {
        return Ok(false);
    }
    match guard {
        Expr::QueueHasRoom(queue, bound) => Ok(*bound == capacity
            && matches!(queue.as_ref(), Expr::Read(Read::Current(found)) if *found == slot)),
        Expr::And(parts) => {
            for part in parts {
                if room_required(part, slot, capacity, meter, depth + 1)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Ok(false),
    }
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
        Literal(sort, value) => {
            if *sort != Sort::Nat {
                words(sort, meter, 0)?;
            }
            fixed_value(value, plan, meter)
        }
        Read(_) => Ok(()),
        Not(arg) | Field(arg, _) | Length(arg) | QueueHasRoom(arg, _) => visit(arg),
        Eq(a, b) | Less(a, b) => {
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
