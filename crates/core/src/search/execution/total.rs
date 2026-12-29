//! Conservative totality and read-dependency analysis of already typed IR.
use std::collections::BTreeSet;

use super::*;
use crate::budget::StaticTypeBudget;

#[derive(Clone, Copy, Default)]
pub(in crate::search) struct Reads {
    pub current: bool,
    pub next: bool,
    pub observed: bool,
}

impl Reads {
    fn join(&mut self, other: Self) {
        self.current |= other.current;
        self.next |= other.next;
        self.observed |= other.observed;
    }
}

pub(in crate::search) struct Analysis<'a> {
    meter: &'a Meter,
    depth: usize,
    allow_map_literals: bool,
    #[cfg(feature = "behavioral-reduction-study")]
    charge_context_copies: bool,
    #[cfg(feature = "behavioral-reduction-study")]
    work_limited: bool,
}

impl<'a> Analysis<'a> {
    pub fn new(meter: &'a Meter) -> Self {
        Self {
            meter,
            depth: 0,
            allow_map_literals: true,
            #[cfg(feature = "behavioral-reduction-study")]
            charge_context_copies: false,
            #[cfg(feature = "behavioral-reduction-study")]
            work_limited: false,
        }
    }

    #[cfg(feature = "behavioral-reduction-study")]
    pub fn new_for_audit(meter: &'a Meter) -> Self {
        Self {
            charge_context_copies: true,
            ..Self::new(meter)
        }
    }

    pub fn begin_action_analysis(&mut self) {
        self.allow_map_literals = false;
    }

    pub fn work(&self) -> u64 {
        self.meter.work()
    }

    #[cfg(feature = "behavioral-reduction-study")]
    pub fn work_limited(&self) -> bool {
        self.work_limited
    }

    pub fn prove(&mut self, expr: &Expr, cx: &mut Context<'_, Sort>) -> Option<Reads> {
        #[cfg(feature = "branch-observation-study")]
        if let Expr::ObserveBranch(_, _, expression) | Expr::ObserveCondition(_, expression) = expr
        {
            let mut reads = self.prove(expression, cx)?;
            reads.observed = true;
            return Some(reads);
        }
        if self.depth >= 32 {
            return None;
        }
        if self.meter.charge().is_err() {
            #[cfg(feature = "behavioral-reduction-study")]
            {
                self.work_limited = true;
            }
            return None;
        }
        self.depth += 1;
        let result = self.node(expr, cx);
        self.depth -= 1;
        result
    }

    fn node(&mut self, expr: &Expr, cx: &mut Context<'_, Sort>) -> Option<Reads> {
        // Every intermediate constructed value must fit the evaluator's node cap.
        // A finite type alone does not establish this for large sets/records.
        let sort = self.sort(expr, cx)?;
        sort.maximum_value_nodes()?;
        use Expr::*;
        let mut reads = Reads::default();
        match expr {
            #[cfg(feature = "branch-observation-study")]
            ObserveBranch(..) | ObserveCondition(..) => {
                unreachable!("observation is transparent to totality")
            }
            Literal(..) | Read(crate::Read::Constant(_) | crate::Read::Binding(_)) => {}
            Read(crate::Read::Current(_)) => reads.current = true,
            Read(crate::Read::Next(_)) => reads.next = true,
            MakeMap(keys, _, entries) if self.allow_map_literals => {
                if keys.width().ok()? != entries.len() {
                    return None;
                }
                let mut used = BTreeSet::new();
                for (key, value) in entries {
                    let Literal(_, key_value) = key else {
                        return None;
                    };
                    reads.join(self.prove(key, cx)?);
                    // Distinct inhabitants covering the key cardinality make the map total.
                    if !used.insert(key_value) {
                        return None;
                    }
                    reads.join(self.prove(value, cx)?);
                }
            }
            Head(_) | Append(..) | RemoveFirst(..) | MakeMap(..) | Join(..) => return None,
            Not(a) | Field(a, _) | Length(a) | Acyclic(a) | QueueHasRoom(a, _) => {
                reads.join(self.prove(a, cx)?);
            }
            Eq(a, b)
            | Get(a, b)
            | Contains(a, b)
            | Union(a, b)
            | Subset(a, b)
            | Reachable(a, b)
            | Insert(a, b)
            | Less(a, b) => {
                reads.join(self.prove(a, cx)?);
                reads.join(self.prove(b, cx)?);
            }
            Put(a, b, c) | If(a, b, c) | QueueCanTake(a, b, c) => {
                reads.join(self.prove(a, cx)?);
                reads.join(self.prove(b, cx)?);
                reads.join(self.prove(c, cx)?);
            }
            And(parts)
            | Or(parts)
            | Record(parts)
            | MakeSet(_, parts)
            | MakeSeq(_, _, parts)
            | AllDistinct(parts) => {
                for part in parts {
                    reads.join(self.prove(part, cx)?);
                }
            }
            All(keys, body) | Any(keys, body) | Tabulate(keys, body) | FilterDomain(keys, body) => {
                keys.axis_width().ok()?;
                cx.bindings.push(keys.clone());
                let body = self.prove(body, cx);
                cx.bindings.pop();
                reads.join(body?);
            }
            AllIn(items, body)
            | AnyIn(items, body)
            | Filter(items, body)
            | MapEach(items, body) => {
                reads.join(self.prove(items, cx)?);
                let Sort::Set(item) = self.sort(items, cx)? else {
                    return None;
                };
                cx.bindings.push(*item);
                let body = self.prove(body, cx);
                cx.bindings.pop();
                reads.join(body?);
            }
            Call(arguments, body) => {
                let mut frame = Vec::new();
                for argument in arguments {
                    reads.join(self.prove(argument, cx)?);
                    let sort = self.sort(argument, cx)?;
                    frame.push(sort);
                }
                let caller = std::mem::replace(&mut cx.bindings, frame);
                let body = self.prove(body, cx);
                cx.bindings = caller;
                reads.join(body?);
            }
        }
        Some(reads)
    }

    fn sort(&mut self, expr: &Expr, cx: &Context<'_, Sort>) -> Option<Sort> {
        #[cfg(feature = "behavioral-reduction-study")]
        if self.charge_context_copies {
            let slots = cx.bindings.len().checked_add(cx.scope.len())?;
            if !self.meter.try_charge(u64::try_from(slots).ok()?) {
                self.work_limited = true;
                return None;
            }
        }
        let typing = StaticTypeBudget::new();
        let result = expr.sort(&mut Context {
            constants: cx.constants,
            current: cx.current,
            next: cx.next,
            bindings: cx.bindings.clone(),
            scope: cx.scope.clone(),
            meter: Some(self.meter),
            typing: Some(&typing),
            runtime: Default::default(),
            storage: None,
        });
        #[cfg(feature = "behavioral-reduction-study")]
        if matches!(result, Err(Diagnostic::WorkLimit)) {
            self.work_limited = true;
        }
        result.ok()
    }
}
