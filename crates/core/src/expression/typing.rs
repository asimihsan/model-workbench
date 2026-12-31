use super::{Context, Diagnostic, Expr, Sort, require};
use crate::budget::StaticTypeBudget;

impl Expr {
    pub(crate) fn sort(&self, cx: &mut Context<'_, Sort>) -> Result<Sort, Diagnostic> {
        use Expr::*;
        #[cfg(all(
            feature = "branch-observation-study",
            feature = "behavioral-reduction-study"
        ))]
        if matches!(self, ObserveBranch(..) | ObserveCondition(..))
            && let Some(typing) = cx.typing
        {
            typing.note_observation_marker()?;
        }
        #[cfg(feature = "branch-observation-study")]
        if let ObserveBranch(_, _, expression) = self {
            return expression.sort(cx);
        }
        #[cfg(feature = "branch-observation-study")]
        if let ObserveCondition(_, expression) = self {
            require(expression.sort(cx)?, &Sort::Bool)?;
            return Ok(Sort::Bool);
        }
        let _frame = cx.typing.map(StaticTypeBudget::enter).transpose()?;
        cx.charge()?;
        let mismatch = Diagnostic::TypeMismatch;
        Ok(match self {
            #[cfg(feature = "branch-observation-study")]
            ObserveBranch(..) | ObserveCondition(..) => {
                unreachable!("observation is transparent to typing")
            }
            Literal(sort, value) => {
                sort.register(&mut cx.scope)?;
                if let Some(budget) = cx.typing {
                    budget.account_value(value)?;
                }
                if let Some(meter) = cx.meter {
                    value.account_nodes(&mut 0, Some(meter))?;
                }
                if !sort.accepts(value) {
                    return Err(Diagnostic::InvalidLiteral);
                }
                sort.clone()
            }
            Read(read) => cx.read(*read)?.clone(),
            Join(left, right, left_columns, right_columns) => super::join::sort(
                left.sort(cx)?,
                right.sort(cx)?,
                *left_columns,
                *right_columns,
            )?,
            Eq(a, b) => {
                require(a.sort(cx)?, &b.sort(cx)?)?;
                Sort::Bool
            }
            Not(a) => {
                require(a.sort(cx)?, &Sort::Bool)?;
                Sort::Bool
            }
            And(parts) | Or(parts) => {
                for part in parts {
                    require(part.sort(cx)?, &Sort::Bool)?;
                }
                Sort::Bool
            }
            If(condition, yes, no) => {
                require(condition.sort(cx)?, &Sort::Bool)?;
                let sort = yes.sort(cx)?;
                require(no.sort(cx)?, &sort)?;
                sort
            }
            All(sort, body) | Any(sort, body) => {
                sort.register(&mut cx.scope)?;
                sort.axis_width()?;
                cx.with_binding(sort.clone(), |cx| require(body.sort(cx)?, &Sort::Bool))?;
                Sort::Bool
            }
            FilterDomain(sort, body) => {
                sort.register(&mut cx.scope)?;
                sort.axis_width()?;
                cx.with_binding(sort.clone(), |cx| require(body.sort(cx)?, &Sort::Bool))?;
                Sort::Set(Box::new(sort.clone()))
            }
            AllIn(items, body)
            | AnyIn(items, body)
            | Filter(items, body)
            | MapEach(items, body) => {
                let Sort::Set(item) = items.sort(cx)? else {
                    return Err(mismatch);
                };
                let result = cx.with_binding(*item.clone(), |cx| body.sort(cx))?;
                if matches!(self, MapEach(..)) {
                    Sort::Set(Box::new(result))
                } else {
                    require(result, &Sort::Bool)?;
                    if matches!(self, Filter(..)) {
                        Sort::Set(item)
                    } else {
                        Sort::Bool
                    }
                }
            }
            Tabulate(keys, body) => {
                keys.register(&mut cx.scope)?;
                keys.axis_width()?;
                let values = cx.with_binding(keys.clone(), |cx| body.sort(cx))?;
                Sort::Map(Box::new(keys.clone()), Box::new(values))
            }
            Union(left, right) | Subset(left, right) => {
                let sort = left.sort(cx)?;
                if !matches!(sort, Sort::Set(_)) {
                    return Err(mismatch);
                }
                require(right.sort(cx)?, &sort)?;
                if matches!(self, Union(..)) {
                    sort
                } else {
                    Sort::Bool
                }
            }
            MakeSet(item, entries) | MakeSeq(item, _, entries) => {
                item.register(&mut cx.scope)?;
                for entry in entries {
                    require(entry.sort(cx)?, item)?;
                }
                if let MakeSeq(_, capacity, _) = self {
                    if entries.len() > *capacity {
                        return Err(Diagnostic::SequenceFull);
                    }
                    Sort::Seq(Box::new(item.clone()), *capacity)
                } else {
                    Sort::Set(Box::new(item.clone()))
                }
            }
            MakeMap(keys, values, entries) => {
                keys.register(&mut cx.scope)?;
                values.register(&mut cx.scope)?;
                if keys.width()? != entries.len() {
                    return Err(mismatch);
                }
                for (key, value) in entries {
                    require(key.sort(cx)?, keys)?;
                    require(value.sort(cx)?, values)?;
                }
                Sort::Map(Box::new(keys.clone()), Box::new(values.clone()))
            }
            Reachable(edges, start) => {
                let Sort::Set(item) = edges.sort(cx)? else {
                    return Err(mismatch);
                };
                let Sort::Record(fields) = *item else {
                    return Err(mismatch);
                };
                let [from, to] = fields.as_slice() else {
                    return Err(mismatch);
                };
                require(from.clone(), to)?;
                require(start.sort(cx)?, from)?;
                Sort::Set(Box::new(from.clone()))
            }
            Acyclic(edges) => {
                let Sort::Set(item) = edges.sort(cx)? else {
                    return Err(mismatch);
                };
                let Sort::Record(fields) = *item else {
                    return Err(mismatch);
                };
                let [from, to] = fields.as_slice() else {
                    return Err(mismatch);
                };
                if !matches!(from, Sort::Atom { .. }) {
                    return Err(mismatch);
                }
                require(from.clone(), to)?;
                Sort::Bool
            }
            AllDistinct(maps) => {
                let mut domain = None;
                if maps.is_empty() {
                    return Err(mismatch);
                }
                for map in maps {
                    let Sort::Map(keys, _) = map.sort(cx)? else {
                        return Err(mismatch);
                    };
                    if let Some(expected) = &domain {
                        require(*keys, expected)?;
                    } else {
                        domain = Some(*keys);
                    }
                }
                Sort::Bool
            }
            Call(arguments, body) => {
                let frame = arguments
                    .iter()
                    .map(|arg| arg.sort(cx))
                    .collect::<Result<_, _>>()?;
                cx.with_frame(frame, |cx| body.sort(cx))?
            }
            Record(fields) => Sort::Record(
                fields
                    .iter()
                    .map(|f| f.sort(cx))
                    .collect::<Result<_, _>>()?,
            ),
            Field(record, index) => {
                let Sort::Record(fields) = record.sort(cx)? else {
                    return Err(mismatch);
                };
                fields.get(*index).cloned().ok_or(mismatch)?
            }
            Get(map, key) | Put(map, key, _) => {
                let Sort::Map(keys, values) = map.sort(cx)? else {
                    return Err(mismatch);
                };
                require(key.sort(cx)?, &keys)?;
                if let Put(_, _, value) = self {
                    require(value.sort(cx)?, &values)?;
                    Sort::Map(keys, values)
                } else {
                    *values
                }
            }
            Contains(collection, value) | Insert(collection, value) => {
                let sort = collection.sort(cx)?;
                match &sort {
                    Sort::Set(item) => require(value.sort(cx)?, item)?,
                    Sort::Seq(item, _) if matches!(self, Contains(..)) => {
                        require(value.sort(cx)?, item)?
                    }
                    _ => return Err(mismatch),
                }
                if matches!(self, Contains(..)) {
                    Sort::Bool
                } else {
                    sort
                }
            }
            Length(collection) => match collection.sort(cx)? {
                Sort::Seq(_, _) | Sort::Set(_) => Sort::Nat,
                _ => return Err(mismatch),
            },
            Head(seq) | Append(seq, _, _) | RemoveFirst(seq, _) => {
                #[cfg(feature = "behavioral-reduction-study")]
                if let Some(typing) = cx.typing {
                    typing.partial_queue_op.set(true);
                }
                let sort = seq.sort(cx)?;
                let Sort::Seq(item, cap) = &sort else {
                    return Err(mismatch);
                };
                match self {
                    Head(_) => *item.clone(),
                    Append(_, value, bound) if bound == cap => {
                        require(value.sort(cx)?, item)?;
                        sort
                    }
                    Append(..) => return Err(mismatch),
                    RemoveFirst(_, value) => {
                        require(value.sort(cx)?, item)?;
                        sort
                    }
                    _ => unreachable!(),
                }
            }
            QueueHasRoom(seq, cap) => {
                let Sort::Seq(_, actual) = seq.sort(cx)? else {
                    return Err(mismatch);
                };
                if actual != *cap {
                    return Err(mismatch);
                }
                Sort::Bool
            }
            QueueCanTake(seq, value, fifo) => {
                let Sort::Seq(item, _) = seq.sort(cx)? else {
                    return Err(mismatch);
                };
                require(value.sort(cx)?, &item)?;
                require(fifo.sort(cx)?, &Sort::Bool)?;
                Sort::Bool
            }
            Less(a, b) => {
                require(a.sort(cx)?, &Sort::Nat)?;
                require(b.sort(cx)?, &Sort::Nat)?;
                Sort::Bool
            }
        })
    }
}
