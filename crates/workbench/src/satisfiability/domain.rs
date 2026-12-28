use std::{collections::BTreeMap, rc::Rc};

use model_workbench_core::{Expr, Read, Sort, Value, ValueRef};

use crate::{Diagnostic, DiagnosticKind};

use super::circuit::{Circuit, Literal};

#[derive(Clone, Debug)]
pub(super) enum Choice {
    Fixed(Value),
    Boolean(Literal),
    Set(BTreeMap<Value, Literal>),
    Map(BTreeMap<Value, Rc<Choice>>),
    /// Exactly one branch is true for each admitted assignment.
    OneOf(Vec<(Value, Literal)>),
}

impl Choice {
    #[cfg(all(
        feature = "owned-structural-solver",
        feature = "instrumentation",
        not(target_family = "wasm")
    ))]
    pub(super) fn block_assignment(
        &self,
        bits: &[bool],
        block: &mut Vec<i32>,
        cap: usize,
    ) -> Option<()> {
        fn test(bits: &[bool], literal: Literal) -> Option<bool> {
            let signed = literal.signed();
            bits.get(signed.unsigned_abs() as usize - 1)
                .map(|&bit| bit == (signed > 0))
        }

        let mut push = |literal: Literal| {
            let value = test(bits, literal)?;
            if block.len() == cap {
                return None;
            }
            block.push(if value {
                -literal.signed()
            } else {
                literal.signed()
            });
            Some(())
        };
        match self {
            Self::Fixed(_) => Some(()),
            Self::Boolean(literal) => push(*literal),
            Self::Set(members) => members.values().try_for_each(|&literal| push(literal)),
            Self::Map(entries) => entries
                .values()
                .try_for_each(|value| value.block_assignment(bits, block, cap)),
            Self::OneOf(values) => {
                let (_, selected) = values
                    .iter()
                    .find(|(_, literal)| test(bits, *literal) == Some(true))?;
                push(*selected)
            }
        }
    }

    pub(super) fn max_nodes(&self) -> Result<usize, Diagnostic> {
        let nodes = |value: &Value| value.logical_nodes().map_err(|_| node_limit());
        match self {
            Self::Fixed(value) => nodes(value),
            Self::Boolean(_) => Ok(1),
            Self::OneOf(values) => values
                .iter()
                .try_fold(0, |max, (value, _)| Ok(max.max(nodes(value)?))),
            Self::Set(values) => values
                .keys()
                .try_fold(1, |sum, key| add_nodes(sum, nodes(key)?)),
            Self::Map(entries) => entries.iter().try_fold(1, |sum, (key, value)| {
                add_nodes(add_nodes(sum, nodes(key)?)?, value.max_nodes()?)
            }),
        }
    }

    pub(super) fn decode(&self, assignment: &[bool]) -> Option<Value> {
        let test = |literal: Literal| {
            let signed = literal.signed();
            assignment
                .get(signed.unsigned_abs() as usize - 1)
                .map(|&value| value == (signed > 0))
        };
        match self {
            Self::Fixed(value) => Some(value.clone()),
            Self::Boolean(literal) => test(*literal).map(Value::Bool),
            Self::Set(members) => {
                let mut values = std::collections::BTreeSet::new();
                for (value, literal) in members {
                    if test(*literal)? {
                        values.insert(value.clone());
                    }
                }
                Some(Value::Set(values))
            }
            Self::Map(entries) => {
                let mut values = BTreeMap::new();
                for (key, value) in entries {
                    values.insert(key.clone(), value.decode(assignment)?);
                }
                Some(Value::Map(values))
            }
            Self::OneOf(values) => {
                let mut selected = None;
                for (value, literal) in values {
                    if test(*literal)? {
                        if selected.is_some() {
                            return None;
                        }
                        selected = Some(value.clone());
                    }
                }
                selected
            }
        }
    }
}

pub(super) fn input(
    sort: &Sort,
    fixed: Option<&Value>,
    circuit: &mut Circuit,
    budget: &mut CandidateBudget,
) -> Result<Choice, Diagnostic> {
    if let Some(value) = fixed {
        budget.reserve(value.logical_nodes().map_err(|_| node_limit())?)?;
        return Ok(Choice::Fixed(value.clone()));
    }
    if sort.maximum_value_nodes().is_none() {
        return Err(node_limit());
    }
    match sort {
        Sort::Bool => Ok(Choice::Boolean(circuit.variable()?)),
        Sort::Atom { .. } => select(budget.values(sort, 1)?, circuit),
        Sort::Set(item) => {
            let mut choices = BTreeMap::new();
            for value in budget.values(item, 1)? {
                choices.insert(value, circuit.variable()?);
            }
            Ok(Choice::Set(choices))
        }
        Sort::Map(key, value) => {
            let keys = budget.values(key, 1)?;
            if keys.is_empty() {
                return Ok(Choice::Map(BTreeMap::new()));
            }
            if matches!(value.as_ref(), Sort::Bool) {
                let entries = keys
                    .into_iter()
                    .map(|key| Ok((key, Rc::new(Choice::Boolean(circuit.variable()?)))))
                    .collect::<Result<_, Diagnostic>>()?;
                return Ok(Choice::Map(entries));
            }
            let values = budget.values(value, keys.len() + 1)?;
            let mut entries = BTreeMap::new();
            for key in keys {
                entries.insert(key, Rc::new(select(values.clone(), circuit)?));
            }
            Ok(Choice::Map(entries))
        }
        _ => Err(unsupported(
            "free constant outside the Boolean, finite atom, set and map fragment",
        )),
    }
}

/// Only the first fact can supply a bound. A later fact cannot justify
/// skipping an earlier evaluation on a configuration that it would exclude.
pub(super) fn relation_upper_bound<'a>(
    declarations: &[(&'a Sort, Option<&'a Value>)],
    facts: &[Expr],
) -> Option<(usize, &'a Value)> {
    let Expr::Subset(left, right) = facts.first()? else {
        return None;
    };
    let (Expr::Read(Read::Constant(index)), Expr::Read(Read::Constant(permitted))) =
        (left.as_ref(), right.as_ref())
    else {
        return None;
    };
    let &(sort, None) = declarations.get(*index)? else {
        return None;
    };
    let &(permitted_sort, Some(value)) = declarations.get(*permitted)? else {
        return None;
    };
    let Sort::Set(item) = sort else {
        return None;
    };
    // Limit the experiment to the same finite element sorts as full
    // allocation. Both constants were checked against their sorts.
    if sort != permitted_sort || ensure_tuple_sort(item).is_err() {
        return None;
    }
    Some((*index, value))
}

pub(super) fn bounded_relation(
    sort: &Sort,
    permitted: &Value,
    circuit: &mut Circuit,
    budget: &mut CandidateBudget,
) -> Result<Choice, Diagnostic> {
    let (Sort::Set(_), ValueRef::Set(values)) = (sort, permitted.kind()) else {
        return Err(unsupported("relation upper bound is not a typed set"));
    };
    if values.len() > budget.tuple_limit {
        return Err(width_limit());
    }
    // The complete permitted set bounds the materialized size of every
    // possible subset, including the case where all optional bits are true.
    budget.reserve(permitted.logical_nodes().map_err(|_| node_limit())?)?;
    let mut choices = BTreeMap::new();
    for value in values.iter() {
        choices.insert(value.clone(), circuit.variable()?);
    }
    Ok(Choice::Set(choices))
}

fn select(values: Vec<Value>, circuit: &mut Circuit) -> Result<Choice, Diagnostic> {
    if values.is_empty() {
        circuit.assert(Literal::FALSE)?;
        return Ok(Choice::OneOf(Vec::new()));
    }
    if values.len() == 1 {
        return Ok(Choice::Fixed(values.into_iter().next().expect("one value")));
    }
    let mut seen = Literal::FALSE;
    let mut branches = Vec::with_capacity(values.len());
    for value in values {
        let label = circuit.variable()?;
        let overlaps = circuit.conjunction(vec![seen, label])?;
        circuit.assert(overlaps.negated())?;
        seen = circuit.either(vec![seen, label])?;
        branches.push((value, label));
    }
    circuit.assert(seen)?;
    Ok(Choice::OneOf(branches))
}

pub(super) struct CandidateBudget {
    tuple_limit: usize,
    remaining_nodes: usize,
}

impl CandidateBudget {
    pub(super) fn new(tuple_limit: usize, remaining_nodes: usize) -> Self {
        Self {
            tuple_limit,
            remaining_nodes,
        }
    }

    pub(super) fn reserve(&mut self, count: usize) -> Result<(), Diagnostic> {
        self.remaining_nodes = self
            .remaining_nodes
            .checked_sub(count)
            .ok_or_else(candidate_limit)?;
        Ok(())
    }

    pub(super) fn values(&mut self, sort: &Sort, copies: usize) -> Result<Vec<Value>, Diagnostic> {
        let width = column_width(sort, self.tuple_limit)?;
        if width == 0 {
            return Ok(Vec::new());
        }
        let nodes = sort.maximum_value_nodes().ok_or_else(node_limit)?;
        let count = width
            .checked_mul(nodes)
            .and_then(|count| count.checked_mul(copies))
            .ok_or_else(candidate_limit)?;
        self.reserve(count)?;
        (0..width)
            .map(|index| column_value(sort, index, self.tuple_limit))
            .collect()
    }
}

fn candidate_limit() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "finite Boolean lowering exceeds its candidate node budget",
    )
}

fn column_width(sort: &Sort, limit: usize) -> Result<usize, Diagnostic> {
    ensure_tuple_sort(sort)?;
    let width = sort.width().map_err(|_| width_limit())?;
    if width > limit {
        Err(width_limit())
    } else {
        Ok(width)
    }
}

fn ensure_tuple_sort(sort: &Sort) -> Result<(), Diagnostic> {
    match sort {
        Sort::Bool | Sort::Atom { .. } => Ok(()),
        Sort::Record(fields) => fields.iter().try_for_each(ensure_tuple_sort),
        _ => Err(unsupported(
            "symbolic domains require Boolean, atom or tuple columns",
        )),
    }
}

pub(super) fn add_nodes(sum: usize, nodes: usize) -> Result<usize, Diagnostic> {
    sum.checked_add(nodes)
        .filter(|&count| count <= model_workbench_core::MAX_VALUE_NODES)
        .ok_or_else(node_limit)
}

pub(super) fn node_limit() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "finite Boolean lowering cannot certify the value node limit",
    )
}

fn column_value(sort: &Sort, mut index: usize, limit: usize) -> Result<Value, Diagnostic> {
    match sort {
        Sort::Bool => Ok(Value::Bool(index != 0)),
        Sort::Atom { name, .. } => Ok(Value::Atom(name.clone(), index)),
        Sort::Record(fields) => {
            let mut row = Vec::with_capacity(fields.len());
            for field in fields.iter().rev() {
                let width = column_width(field, limit)?;
                row.push(column_value(field, index % width, limit)?);
                index /= width;
            }
            row.reverse();
            Ok(Value::Record(row))
        }
        _ => Err(unsupported(
            "symbolic domains require Boolean, atom or tuple columns",
        )),
    }
}

fn width_limit() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "finite Boolean lowering exceeds its tuple limit",
    )
}

pub(super) fn unsupported(message: &str) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Unsupported, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::satisfiability::circuit::Limits;

    #[test]
    fn bounded_relation_checks_tuple_and_node_limits_before_allocating_bits() {
        let sort = Sort::Set(Box::new(Sort::Bool));
        let permitted = Value::Set(
            [Value::Bool(false), Value::Bool(true)]
                .into_iter()
                .collect(),
        );
        let mut circuit = Circuit::new(Limits {
            variables: 3,
            clauses: 1,
            literal_occurrences: 1,
            clause_width: 1,
        })
        .unwrap();
        for (tuples, nodes) in [(1, 3), (2, 2)] {
            let mut budget = CandidateBudget::new(tuples, nodes);
            assert_eq!(
                bounded_relation(&sort, &permitted, &mut circuit, &mut budget)
                    .unwrap_err()
                    .kind,
                DiagnosticKind::Cutoff
            );
        }
        let mut budget = CandidateBudget::new(2, 3);
        let choice = bounded_relation(&sort, &permitted, &mut circuit, &mut budget).unwrap();
        assert_eq!(choice.decode(&[true, true, true]), Some(permitted));
        assert_eq!(circuit.finish().variables, 3);
    }

    #[test]
    fn candidate_budget_counts_nodes_and_copies_across_calls() {
        let pair = Sort::Record(vec![Sort::Bool, Sort::Bool]);
        let mut budget = CandidateBudget::new(4, 25);
        assert_eq!(budget.values(&pair, 2).unwrap().len(), 4);
        assert_eq!(
            budget.values(&Sort::Bool, 1).unwrap_err().kind,
            DiagnosticKind::Cutoff
        );
        let singleton = Sort::Record(vec![]);
        assert_eq!(budget.values(&singleton, 1).unwrap().len(), 1);
        assert_eq!(
            budget.values(&singleton, 1).unwrap_err().kind,
            DiagnosticKind::Cutoff
        );
    }
}
