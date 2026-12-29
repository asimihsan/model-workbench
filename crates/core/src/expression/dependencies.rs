//! Conservative syntactic dependencies for checked expressions.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use super::{Expr, Read};
use crate::Value;

const NODE_LIMIT: usize = 65_536;

/// Each fact's sorted, unique axis indexes in the unfixed traversal tuple.
///
/// Every branch and eager argument participates, even if a particular run
/// would ignore its value. The caller can fall back to unoptimized traversal
/// if analysis exhausts its optional work limit.
pub(crate) fn projections(facts: &[Expr], fixed: &[Option<Value>]) -> Option<Vec<Vec<usize>>> {
    if facts.is_empty() {
        return Some(Vec::new());
    }
    if facts.len() > NODE_LIMIT {
        return None;
    }
    let mut next = 0;
    let axes: Vec<_> = fixed
        .iter()
        .map(|value| {
            if value.is_some() {
                None
            } else {
                let axis = next;
                next += 1;
                Some(axis)
            }
        })
        .collect();
    let mut remaining = NODE_LIMIT;
    let mut projections = Vec::new();
    for fact in facts {
        let mut reads = BTreeSet::new();
        let mut walk = Walk::<_, false>::new(remaining, |read| {
            if let Read::Constant(index) = read
                && let Some(axis) = *axes.get(index)?
            {
                reads.insert(axis);
            }
            Some(())
        });
        walk.expr(fact)?;
        remaining = walk.remaining;
        projections.push(reads.into_iter().collect());
    }
    Some(projections)
}

struct Walk<F, const BOUNDED: bool> {
    depth_left: u8,
    read: F,
    remaining: usize,
    // Constant and state reads do not depend on the helper's binding frame.
    // Every call still visits its eager arguments.
    bodies: HashSet<*const Expr>,
    #[cfg(feature = "behavioral-reduction-study")]
    visit_call_bodies: bool,
}

#[cfg(feature = "behavioral-reduction-study")]
use crate::Diagnostic;

impl<F: FnMut(Read) -> Option<()>, const BOUNDED: bool> Walk<F, BOUNDED> {
    fn new(remaining: usize, read: F) -> Self {
        Self {
            depth_left: 64,
            read,
            remaining,
            bodies: HashSet::new(),
            #[cfg(feature = "behavioral-reduction-study")]
            visit_call_bodies: true,
        }
    }

    fn expr(&mut self, expression: &Expr) -> Option<()> {
        if BOUNDED {
            self.depth_left = self.depth_left.checked_sub(1)?;
        }
        let result = self.visit(expression);
        if BOUNDED {
            self.depth_left += 1;
        }
        result
    }

    fn visit(&mut self, expression: &Expr) -> Option<()> {
        use Expr::*;
        #[cfg(feature = "branch-observation-study")]
        if let ObserveBranch(_, _, expression) | ObserveCondition(_, expression) = expression {
            if BOUNDED {
                self.remaining = self.remaining.checked_sub(1)?;
            }
            return self.expr(expression);
        }
        self.remaining = self.remaining.checked_sub(1)?;
        match expression {
            #[cfg(feature = "branch-observation-study")]
            ObserveBranch(..) | ObserveCondition(..) => {
                unreachable!("observation is transparent to dependencies")
            }
            Read(read) => (self.read)(*read)?,
            Literal(..) => {}
            Acyclic(a)
            | Not(a)
            | FilterDomain(_, a)
            | All(_, a)
            | Any(_, a)
            | Tabulate(_, a)
            | Field(a, _)
            | Head(a)
            | Length(a)
            | QueueHasRoom(a, _) => self.expr(a)?,
            Eq(a, b)
            | AllIn(a, b)
            | AnyIn(a, b)
            | Filter(a, b)
            | MapEach(a, b)
            | Join(a, b, _, _)
            | Union(a, b)
            | Subset(a, b)
            | Reachable(a, b)
            | Get(a, b)
            | Contains(a, b)
            | Insert(a, b)
            | Less(a, b)
            | Append(a, b, _)
            | RemoveFirst(a, b) => {
                self.expr(a)?;
                self.expr(b)?;
            }
            If(a, b, c) | Put(a, b, c) | QueueCanTake(a, b, c) => {
                self.expr(a)?;
                self.expr(b)?;
                self.expr(c)?;
            }
            AllDistinct(parts)
            | And(parts)
            | Or(parts)
            | MakeSet(_, parts)
            | MakeSeq(_, _, parts)
            | Record(parts) => {
                self.exprs(parts)?;
            }
            MakeMap(_, _, entries) => {
                for (key, value) in entries {
                    self.expr(key)?;
                    self.expr(value)?;
                }
            }
            Call(arguments, body) => {
                // Arguments are eager, even when the body never reads them
                // or when a prior call already visited the shared body.
                self.exprs(arguments)?;
                #[cfg(feature = "behavioral-reduction-study")]
                if !self.visit_call_bodies {
                    return Some(());
                }
                // The bounded inspection also validates depth at each
                // call site before running the recursive type checker.
                if BOUNDED || self.bodies.insert(Arc::as_ptr(body)) {
                    self.expr(body)?;
                }
            }
        }
        Some(())
    }

    fn exprs(&mut self, expressions: &[Expr]) -> Option<()> {
        for expression in expressions {
            self.expr(expression)?;
        }
        Some(())
    }
}

/// Check that no expression reads a selected constant, including through helpers.
/// An exhausted dependency walk cannot establish independence.
pub(crate) fn excludes_axes<'a>(
    expressions: impl IntoIterator<Item = &'a Expr>,
    selected_axes: &[bool],
) -> bool {
    let axes: Vec<_> = selected_axes
        .iter()
        .enumerate()
        .map(|(index, selected)| selected.then_some(index))
        .collect();
    let mut walk = Walk::<_, false>::new(NODE_LIMIT, |read| {
        if let Read::Constant(index) = read
            && axes.get(index)?.is_some()
        {
            return None;
        }
        Some(())
    });
    expressions
        .into_iter()
        .all(|expression| walk.expr(expression).is_some())
}

/// Typed slots mentioned by an expression. Grounded and local binders
/// are excluded, while every eager argument and possible branch is visited.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadSlots {
    pub constants: BTreeSet<usize>,
    pub current: BTreeSet<usize>,
    pub next: BTreeSet<usize>,
}

pub(crate) fn read_slots(
    expression: &Expr,
    meter: &crate::Meter,
) -> Result<ReadSlots, crate::Diagnostic> {
    let mut slots = ReadSlots::default();
    let limit = meter.remaining_capped(NODE_LIMIT);
    let mut walk = Walk::<_, true>::new(limit, |read| {
        match read {
            Read::Constant(index) => slots.constants.insert(index),
            Read::Current(index) => slots.current.insert(index),
            Read::Next(index) => slots.next.insert(index),
            Read::Binding(_) => false,
        };
        Some(())
    });
    let complete = walk.expr(expression).is_some();
    if !meter.try_charge((limit - walk.remaining) as u64) || !complete {
        return Err(crate::Diagnostic::WorkLimit);
    }
    Ok(slots)
}

/// Collect current-state slots only. This common walk never substitutes
/// helper bindings and does not certify that evaluation is total.
#[cfg(feature = "behavioral-reduction-study")]
pub(crate) fn current_slots(
    expression: &Expr,
    remaining: &mut usize,
) -> Result<BTreeSet<usize>, Diagnostic> {
    let mut reads = BTreeSet::new();
    let mut walk = Walk::<_, false>::new(*remaining, |read| {
        if let Read::Current(index) = read {
            reads.insert(index);
        }
        Some(())
    });
    let result = walk.expr(expression);
    *remaining = walk.remaining;
    result.ok_or(Diagnostic::WorkLimit)?;
    Ok(reads)
}

/// Extend the action-argument prefix covering one guard expression. Domain
/// iteration appends bindings after the arguments. Helper bodies use a new
/// frame, so their eager arguments alone connect them to the caller frame.
#[cfg(feature = "behavioral-reduction-study")]
pub(crate) fn binding_prefix(
    expression: &Expr,
    arity: usize,
    prefix: &mut usize,
    remaining: &mut usize,
) -> Result<(), Diagnostic> {
    let mut walk = Walk::<_, false>::new(*remaining, |read| {
        if let Read::Binding(index) = read
            && index < arity
        {
            *prefix = (*prefix).max(index + 1);
        }
        Some(())
    });
    walk.visit_call_bodies = false;
    let result = walk.expr(expression);
    *remaining = walk.remaining;
    result.ok_or(Diagnostic::WorkLimit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sort;
    use crate::expression::Context;
    use std::collections::BTreeMap;

    fn constant(index: usize) -> Expr {
        Expr::Read(Read::Constant(index))
    }

    fn literal(value: bool) -> Expr {
        Expr::Literal(Sort::Bool, Value::Bool(value))
    }

    #[test]
    fn calls_keep_eager_arguments_and_body_reads_in_declaration_axis_order() {
        let body = Arc::new(Expr::And(vec![constant(5), constant(2), constant(5)]));
        let facts = [
            Expr::Call(vec![constant(4), constant(1)], Arc::clone(&body)),
            Expr::And(vec![
                Expr::Call(vec![constant(4)], Arc::clone(&body)),
                Expr::Call(vec![constant(3)], body),
            ]),
        ];
        let fixed = [None, Some(Value::Bool(true)), None, None, None, None];
        // Constant zero is unused. Fixed constant one has no traversal axis.
        // The eager reads of constants three and four are required even
        // though the helper ignores both arguments.
        assert_eq!(
            projections(&facts, &fixed),
            Some(vec![vec![1, 3, 4], vec![1, 2, 3, 4]])
        );
    }

    #[test]
    fn structural_predicates_include_every_operand() {
        let facts = [
            Expr::Acyclic(Box::new(constant(1))),
            Expr::AllDistinct(vec![constant(2), constant(0)]),
        ];
        assert_eq!(
            projections(&facts, &[None, None, None]),
            Some(vec![vec![1], vec![0, 2]])
        );
    }

    #[test]
    fn analysis_budget_counts_real_visits_and_does_not_unfold_shared_bodies() {
        let mut body = Arc::new(constant(0));
        for _ in 0..20 {
            body = Arc::new(Expr::And(vec![
                Expr::Call(Vec::new(), Arc::clone(&body)),
                Expr::Call(Vec::new(), body),
            ]));
        }
        let fact = Expr::Call(Vec::new(), body);
        assert_eq!(projections(&[fact], &[None]), Some(vec![vec![0]]));

        let at_limit = Expr::And(vec![constant(0); NODE_LIMIT - 1]);
        assert_eq!(projections(&[at_limit], &[None]), Some(vec![vec![0]]));
        let past_limit = Expr::And(vec![constant(0); NODE_LIMIT]);
        assert_eq!(projections(&[past_limit], &[None]), None);
    }

    fn sample(seed: &mut u64, width: usize) -> usize {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((*seed >> 32) as usize) % width
    }

    fn generated(seed: &mut u64, depth: usize) -> Expr {
        if depth == 0 {
            return match sample(seed, 8) {
                6 => literal(false),
                7 => literal(true),
                index => constant(index),
            };
        }
        let op = sample(seed, 7);
        let child = |seed: &mut u64| generated(seed, depth - 1);
        match op {
            0 => Expr::Not(Box::new(child(seed))),
            1 => Expr::And(vec![child(seed), child(seed)]),
            2 => Expr::Or(vec![child(seed), child(seed)]),
            3 => Expr::Eq(Box::new(child(seed)), Box::new(child(seed))),
            4 => Expr::If(
                Box::new(child(seed)),
                Box::new(child(seed)),
                Box::new(child(seed)),
            ),
            5 => Expr::Call(vec![child(seed)], Arc::new(child(seed))),
            _ => {
                let body = Arc::new(Expr::Or(vec![Expr::Read(Read::Binding(0)), child(seed)]));
                Expr::And(vec![
                    Expr::Call(vec![child(seed)], Arc::clone(&body)),
                    Expr::Call(vec![child(seed)], body),
                ])
            }
        }
    }

    #[test]
    fn generated_facts_agree_with_evaluation_on_every_projection_class() {
        let fixed = [
            Some(Value::Bool(true)),
            None,
            Some(Value::Bool(false)),
            None,
            None,
            None,
        ];
        for seed in 0..128 {
            let fact = generated(&mut (seed as u64), 3);
            let axes = &projections(std::slice::from_ref(&fact), &fixed).unwrap()[0];
            let mut oracle = BTreeMap::new();
            for bits in 0..16 {
                let values: Vec<_> = (0..4).map(|axis| bits & (1 << axis) != 0).collect();
                let mut free = values.iter().copied().map(Value::Bool);
                let constants: Vec<_> = fixed
                    .iter()
                    .map(|value| value.clone().unwrap_or_else(|| free.next().unwrap()))
                    .collect();
                let mut context = Context {
                    constants: &constants,
                    current: crate::expression::Current::Slice(&[]),
                    next: &[],
                    bindings: vec![],
                    scope: BTreeMap::new(),
                    meter: None,
                    typing: None,
                    runtime: Default::default(),
                    storage: None,
                };
                let actual = fact.predicate(&mut context).unwrap();
                let key: Vec<_> = axes.iter().map(|&axis| values[axis]).collect();
                if let Some(prior) = oracle.insert(key, actual) {
                    assert_eq!(prior, actual, "seed {seed}, assignment {bits}");
                }
            }
        }
    }
}
