use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use model_workbench_core::{Expr, Sort, Value};

use super::{Choice, Literal, Lowerer, Term, add_nodes, known, node_limit};
use crate::Diagnostic;

impl Lowerer {
    pub(super) fn set_literal(&mut self, sort: &Sort, items: &[Expr]) -> Result<Term, Diagnostic> {
        let mut fixed = BTreeSet::new();
        let mut symbolic = Vec::new();
        let mut nodes = 1;
        for item in items {
            let term = self.expr(item)?;
            if let Some(value) = known(&term) {
                if !fixed.contains(&value) {
                    nodes = add_nodes(nodes, value.logical_nodes().map_err(|_| node_limit())?)?;
                    fixed.insert(value);
                }
            } else {
                // Binding reads can clone a wide symbolic record. Bound
                // retained operands as well as the eventual candidate rows.
                if items.len() > 1 {
                    self.candidate_budget.reserve(term.max_nodes()?)?;
                }
                symbolic.push(term);
            }
        }
        if symbolic.is_empty() {
            return Ok(Term::Known(Value::Set(fixed)));
        }

        let mut rows = BTreeMap::new();
        for value in self.candidate_budget.values(sort, 1)? {
            let included = if fixed.remove(&value) {
                Literal::TRUE
            } else if let [term] = symbolic.as_slice() {
                self.equal_known(term, &value)?
            } else {
                let matches = symbolic
                    .iter()
                    .map(|term| self.equal_known(term, &value))
                    .collect::<Result<_, _>>()?;
                self.circuit.either(matches)?
            };
            rows.insert(value, included);
        }
        rows.extend(fixed.into_iter().map(|value| (value, Literal::TRUE)));
        let choice = Choice::Set(rows);
        choice.max_nodes()?;
        Ok(Term::Input(Rc::new(choice)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DiagnosticKind,
        satisfiability::{
            circuit::{Circuit, Limits},
            domain::CandidateBudget,
        },
    };
    use model_workbench_core::Read;

    #[test]
    fn retained_symbolic_operands_share_the_candidate_node_budget() {
        let set = |nodes| {
            let mut circuit = Circuit::new(Limits {
                variables: 16,
                clauses: 16,
                literal_occurrences: 32,
                clause_width: 8,
            })
            .unwrap();
            let flag = circuit.variable().unwrap();
            let mut lowerer = Lowerer::new(circuit, vec![], CandidateBudget::new(4, nodes), 64);
            lowerer.bindings.push(Term::Fields(vec![
                Term::Input(Rc::new(Choice::Boolean(flag))),
                Term::Known(Value::Bool(false)),
            ]));
            let row = Sort::Record(vec![Sort::Bool, Sort::Bool]);
            let read = || Expr::Read(Read::Binding(0));
            lowerer.set_literal(&row, &[read(), read()])
        };
        // Two retained three-node operands and four three-node candidates.
        assert!(set(18).is_ok());
        for limit in [5, 12, 17] {
            let cutoff = set(limit).err().expect("expected bounded lowering");
            assert_eq!(cutoff.kind, DiagnosticKind::Cutoff);
            assert!(cutoff.message.contains("candidate node budget"));
        }
    }
}
