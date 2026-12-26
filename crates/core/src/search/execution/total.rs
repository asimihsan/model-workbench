//! Conservative totality and read-dependency analysis of already typed IR.
use super::*;
use crate::budget::StaticTypeBudget;

#[derive(Clone, Copy, Default)]
pub(super) struct Reads {
    pub current: bool,
    pub next: bool,
}

impl Reads {
    fn join(&mut self, other: Self) {
        self.current |= other.current;
        self.next |= other.next;
    }
}

pub(super) struct Analysis {
    meter: Meter,
    depth: usize,
}

impl Analysis {
    pub fn new() -> Self {
        Self {
            meter: Meter::new(Some(65_536)),
            depth: 0,
        }
    }

    pub fn work(&self) -> u64 {
        self.meter.work()
    }

    pub fn prove(&mut self, expr: &Expr, cx: &mut Context<'_, Sort>) -> Option<Reads> {
        if self.depth >= 32 {
            return None;
        }
        self.meter.charge().ok()?;
        self.depth += 1;
        let result = self.node(expr, cx);
        self.depth -= 1;
        result
    }

    fn node(&mut self, expr: &Expr, cx: &mut Context<'_, Sort>) -> Option<Reads> {
        // Every intermediate constructed value must fit the evaluator's node cap.
        // A finite type alone does not establish this for large sets/records.
        let sort = self.sort(expr, cx)?;
        if nodes(&sort)? > crate::MAX_VALUE_NODES {
            return None;
        }
        use Expr::*;
        let mut reads = Reads::default();
        match expr {
            Literal(..) | Read(crate::Read::Constant(_) | crate::Read::Binding(_)) => {}
            Read(crate::Read::Current(_)) => reads.current = true,
            Read(crate::Read::Next(_)) => reads.next = true,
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

    fn sort(&self, expr: &Expr, cx: &Context<'_, Sort>) -> Option<Sort> {
        let typing = StaticTypeBudget::new();
        expr.sort(&mut Context {
            constants: cx.constants,
            current: cx.current,
            next: cx.next,
            bindings: cx.bindings.clone(),
            scope: cx.scope.clone(),
            meter: Some(&self.meter),
            typing: Some(&typing),
            runtime: Default::default(),
            storage: None,
        })
        .ok()
    }
}

// Upper bound independent of the platform's ordinal-product representation.
fn nodes(sort: &Sort) -> Option<usize> {
    let add = |a: usize, b: usize| a.checked_add(b).filter(|n| *n <= crate::MAX_VALUE_NODES);
    let collection = |count: usize, entry: usize| add(1, count.checked_mul(entry)?);
    match sort {
        Sort::Bool | Sort::Atom { .. } | Sort::Nat => Some(1),
        Sort::Record(fields) => fields
            .iter()
            .try_fold(1, |sum, field| add(sum, nodes(field)?)),
        Sort::Set(item) => {
            let count = item.width().ok()?;
            if count == 0 {
                Some(1)
            } else {
                collection(count, nodes(item)?)
            }
        }
        Sort::Map(keys, values) => {
            let count = keys.width().ok()?;
            if count == 0 {
                Some(1)
            } else {
                collection(count, add(nodes(keys)?, nodes(values)?)?)
            }
        }
        Sort::Seq(item, capacity) => {
            if *capacity == 0 {
                Some(1)
            } else {
                collection(*capacity, nodes(item)?)
            }
        }
    }
}
