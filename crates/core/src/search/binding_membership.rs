//! A bounded index for a necessary leading sequence-membership guard.

use crate::{Diagnostic, Expr, Meter, Read, Sort, Value, ValueRef};

const MAX_FIELDS: usize = 16;
const MAX_BINDINGS: usize = 8;
const MAX_ENTRIES: usize = 64;
const MAX_PATTERN_NODES: usize = 1_024;

#[derive(Clone, Copy)]
enum Field<'expr> {
    Binding(usize),
    Literal(&'expr Value),
}

pub(super) struct MembershipPlan<'expr> {
    slot: usize,
    fields: Vec<Field<'expr>>,
    arity: usize,
}

impl<'expr> MembershipPlan<'expr> {
    pub(super) fn build(
        variables: &[Sort],
        parameters: &[Sort],
        guard: &'expr Expr,
        meter: &Meter,
    ) -> Result<Option<Self>, Diagnostic> {
        // Decoding other argument sorts can itself fail before the guard runs.
        if parameters.is_empty()
            || parameters.len() > MAX_BINDINGS
            || !parameters
                .iter()
                .all(|sort| matches!(sort, Sort::Bool | Sort::Atom { .. }))
        {
            return Ok(None);
        }
        let bindings = (0..parameters.len())
            .map(Field::Binding)
            .collect::<Vec<_>>();
        let mut budget = PatternBudget {
            meter,
            remaining: MAX_PATTERN_NODES,
        };
        let Some((slot, fields)) = leading_membership(guard, &bindings, &mut budget)? else {
            return Ok(None);
        };
        let Some(Sort::Seq(item, capacity)) = variables.get(slot) else {
            return Ok(None);
        };
        if *capacity > MAX_ENTRIES || !matches!(item.as_ref(), Sort::Record(_)) {
            return Ok(None);
        }
        let mut bound = [false; MAX_BINDINGS];
        for field in &fields {
            if let Field::Binding(binding) = field {
                bound[*binding] = true;
            }
        }
        Ok(bound[..parameters.len()]
            .iter()
            .all(|&value| value)
            .then_some(Self {
                slot,
                fields,
                arity: parameters.len(),
            }))
    }

    pub(super) fn candidates(
        &self,
        state: &[Value],
        meter: &Meter,
    ) -> Result<Vec<Vec<usize>>, Diagnostic> {
        meter.charge()?;
        let Some(ValueRef::Seq(entries)) = state.get(self.slot).map(Value::kind) else {
            return Err(Diagnostic::InvalidRead);
        };
        let mut candidates = Vec::new();
        for entry in entries {
            meter.charge()?;
            let ValueRef::Record(parts) = entry.kind() else {
                return Err(Diagnostic::TypeMismatch);
            };
            if parts.len() != self.fields.len() {
                return Err(Diagnostic::TypeMismatch);
            }
            if let Some(tuple) = self.match_entry(parts, meter)? {
                // Account for a bounded comparison and insertion pass.
                for _ in 0..=candidates.len() {
                    meter.charge()?;
                }
                if let Err(index) = candidates.binary_search(&tuple) {
                    candidates.insert(index, tuple);
                }
            }
        }
        Ok(candidates)
    }

    fn match_entry(
        &self,
        parts: &[Value],
        meter: &Meter,
    ) -> Result<Option<Vec<usize>>, Diagnostic> {
        let mut bindings = [None; MAX_BINDINGS];
        for (field, value) in self.fields.iter().zip(parts) {
            meter.charge()?;
            match *field {
                Field::Literal(expected) if expected != value => return Ok(None),
                Field::Literal(_) => {}
                Field::Binding(index) => {
                    let ordinal = match value.kind() {
                        ValueRef::Bool(value) => usize::from(value),
                        ValueRef::Atom(_, ordinal) => ordinal,
                        _ => return Err(Diagnostic::TypeMismatch),
                    };
                    if bindings[index].is_some_and(|previous| previous != ordinal) {
                        return Ok(None);
                    }
                    bindings[index] = Some(ordinal);
                }
            }
        }
        Ok(Some(
            bindings[..self.arity]
                .iter()
                .map(|value| value.expect("membership covers all action bindings"))
                .collect(),
        ))
    }
}

struct PatternBudget<'a> {
    meter: &'a Meter,
    remaining: usize,
}

impl PatternBudget<'_> {
    fn visit(&mut self) -> Result<bool, Diagnostic> {
        if self.remaining == 0 {
            return Ok(false);
        }
        self.remaining -= 1;
        self.meter.charge()?;
        Ok(true)
    }
}

fn leading_membership<'expr>(
    expression: &'expr Expr,
    bindings: &[Field<'expr>],
    budget: &mut PatternBudget<'_>,
) -> Result<Option<(usize, Vec<Field<'expr>>)>, Diagnostic> {
    if !budget.visit()? {
        return Ok(None);
    }
    match expression {
        Expr::Contains(collection, value) => {
            let Expr::Read(Read::Current(slot)) = collection.as_ref() else {
                return Ok(None);
            };
            Ok(record_fields(value, bindings, budget)?.map(|fields| (*slot, fields)))
        }
        Expr::And(parts) => match parts.first() {
            Some(first) => leading_membership(first, bindings, budget),
            None => Ok(None),
        },
        Expr::Call(arguments, body) => match scalar_fields(arguments, bindings, budget)? {
            Some(frame) => leading_membership(body, &frame, budget),
            None => Ok(None),
        },
        _ => Ok(None),
    }
}

fn record_fields<'expr>(
    expression: &'expr Expr,
    bindings: &[Field<'expr>],
    budget: &mut PatternBudget<'_>,
) -> Result<Option<Vec<Field<'expr>>>, Diagnostic> {
    if !budget.visit()? {
        return Ok(None);
    }
    match expression {
        Expr::Record(fields) => scalar_fields(fields, bindings, budget),
        Expr::Call(arguments, body) => match scalar_fields(arguments, bindings, budget)? {
            Some(frame) => record_fields(body, &frame, budget),
            None => Ok(None),
        },
        _ => Ok(None),
    }
}

fn scalar_fields<'expr>(
    expressions: &'expr [Expr],
    bindings: &[Field<'expr>],
    budget: &mut PatternBudget<'_>,
) -> Result<Option<Vec<Field<'expr>>>, Diagnostic> {
    if expressions.len() > MAX_FIELDS {
        return Ok(None);
    }
    let mut fields = Vec::with_capacity(expressions.len());
    for expression in expressions {
        if !budget.visit()? {
            return Ok(None);
        }
        let field = match expression {
            Expr::Read(Read::Binding(index)) => bindings.get(*index).copied(),
            Expr::Literal(Sort::Atom { .. } | Sort::Bool, value) => Some(Field::Literal(value)),
            _ => None,
        };
        let Some(field) = field else {
            return Ok(None);
        };
        fields.push(field);
    }
    Ok(Some(fields))
}
