use std::{
    collections::{BTreeMap, btree_map::Entry},
    rc::Rc,
    slice::from_ref,
};

use model_workbench_core::{Expr, Sort, Value, ValueRef};

use super::{Choice, Literal, Lowerer, Term, add_nodes, known, members, node_limit, unsupported};
use crate::Diagnostic;

impl Lowerer {
    pub(super) fn singleton_relation(
        &mut self,
        sort: &Sort,
        item: Option<&Expr>,
    ) -> Result<Term, Diagnostic> {
        let Some(item) = item else {
            return Ok(Term::Known(Value::Set(Default::default())));
        };
        let item = self.expr(item)?;
        if let Some(value) = known(&item) {
            add_nodes(1, value.logical_nodes().map_err(|_| node_limit())?)?;
            return Ok(Term::Known(Value::Set([value].into_iter().collect())));
        }
        let mut rows = BTreeMap::new();
        for value in self.candidate_budget.values(sort, 1)? {
            let included = self.equal_known(&item, &value)?;
            rows.insert(value, included);
        }
        let choice = Choice::Set(rows);
        choice.max_nodes()?;
        Ok(Term::Input(Rc::new(choice)))
    }

    pub(super) fn join(
        &mut self,
        left: &Term,
        right: &Term,
        left_columns: usize,
        right_columns: usize,
    ) -> Result<Term, Diagnostic> {
        let mut by_key = BTreeMap::<&Value, Vec<(&[Value], Literal)>>::new();
        for (row, included) in members(right)? {
            self.charge()?;
            let (key, suffix) = fields(row, right_columns)?
                .split_first()
                .ok_or_else(|| unsupported("empty right join row"))?;
            if included != Literal::FALSE {
                by_key.entry(key).or_default().push((suffix, included));
            }
        }

        let mut rows = BTreeMap::new();
        let mut nodes = 1;
        for (row, left_included) in members(left)? {
            self.charge()?;
            let (key, prefix) = fields(row, left_columns)?
                .split_last()
                .ok_or_else(|| unsupported("empty left join row"))?;
            if left_included == Literal::FALSE {
                continue;
            }
            for &(suffix, right_included) in by_key.get(key).into_iter().flatten() {
                self.charge()?;
                let included = self
                    .circuit
                    .conjunction(vec![left_included, right_included])?;
                if included == Literal::FALSE {
                    continue;
                }
                let output = join_row(prefix, suffix)?;
                match rows.entry(output) {
                    Entry::Occupied(mut entry) => {
                        let present = self.circuit.either(vec![*entry.get(), included])?;
                        entry.insert(present);
                    }
                    Entry::Vacant(entry) => {
                        let width = entry.key().logical_nodes().map_err(|_| node_limit())?;
                        nodes = add_nodes(nodes, width)?;
                        entry.insert(included);
                    }
                }
            }
        }
        Ok(Term::Input(Rc::new(Choice::Set(rows))))
    }
}

fn fields(value: &Value, columns: usize) -> Result<&[Value], Diagnostic> {
    match (value.kind(), columns) {
        (_, 1) => Ok(from_ref(value)),
        (ValueRef::Record(fields), count) if count > 1 && fields.len() == count => Ok(fields),
        _ => Err(unsupported("relational join row arity mismatch")),
    }
}

fn join_row(prefix: &[Value], suffix: &[Value]) -> Result<Value, Diagnostic> {
    let mut fields = prefix.iter().chain(suffix);
    let first = fields
        .next()
        .ok_or_else(|| unsupported("relational join would have no output columns"))?;
    if prefix.len() + suffix.len() == 1 {
        Ok(first.clone())
    } else {
        Ok(Value::Record(
            std::iter::once(first).chain(fields).cloned().collect(),
        ))
    }
}
