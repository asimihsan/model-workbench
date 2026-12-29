//! Conservative finite expression lowering. Unsupported evaluation paths
//! must stay in ordinary Workbench search, even in a constant branch.

mod join;
mod set_literal;

use std::rc::Rc;

use model_workbench_core::{Expr, Value, ValueRef};

use crate::{Diagnostic, DiagnosticKind};

use super::{
    circuit::{Circuit, Literal},
    domain::{CandidateBudget, Choice, add_nodes, node_limit, unsupported},
};

#[derive(Clone)]
enum Term {
    Known(Value),
    Bool(Literal),
    Fields(Vec<Term>),
    Input(Rc<Choice>),
}

impl Term {
    fn max_nodes(&self) -> Result<usize, Diagnostic> {
        match self {
            Self::Known(value) => value.logical_nodes().map_err(|_| node_limit()),
            Self::Bool(_) => Ok(1),
            Self::Input(choice) => choice.max_nodes(),
            Self::Fields(fields) => fields
                .iter()
                .try_fold(1, |sum, field| add_nodes(sum, field.max_nodes()?)),
        }
    }
}

pub(super) struct Lowerer {
    pub(super) circuit: Circuit,
    constants: Vec<Rc<Choice>>,
    bindings: Vec<Term>,
    #[cfg(all(
        feature = "behavioral-reduction-study",
        feature = "owned-structural-solver"
    ))]
    current: Vec<Literal>,
    candidate_budget: CandidateBudget,
    remaining: u64,
}

impl Lowerer {
    pub(super) fn new(
        circuit: Circuit,
        constants: Vec<Rc<Choice>>,
        candidate_budget: CandidateBudget,
        work: u64,
    ) -> Self {
        Self {
            circuit,
            constants,
            bindings: Vec::new(),
            #[cfg(all(
                feature = "behavioral-reduction-study",
                feature = "owned-structural-solver"
            ))]
            current: Vec::new(),
            candidate_budget,
            remaining: work,
        }
    }

    #[cfg(all(
        feature = "behavioral-reduction-study",
        feature = "owned-structural-solver"
    ))]
    pub(super) fn set_boolean_frame(&mut self, state: &[Literal], parameters: &[Literal]) {
        self.current.clear();
        self.current.extend_from_slice(state);
        self.bindings = parameters.iter().copied().map(Term::Bool).collect();
    }

    pub(super) fn predicate(&mut self, expr: &Expr) -> Result<Literal, Diagnostic> {
        let value = self.expr(expr)?;
        boolean(&value)
    }

    fn charge(&mut self) -> Result<(), Diagnostic> {
        #[cfg(all(
            feature = "behavioral-reduction-study",
            feature = "owned-structural-solver"
        ))]
        self.circuit.charge_lowering(1)?;
        self.remaining = self.remaining.checked_sub(1).ok_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::Cutoff,
                "finite Boolean expression work exhausted",
            )
        })?;
        Ok(())
    }

    fn expr(&mut self, expr: &Expr) -> Result<Term, Diagnostic> {
        use Expr::*;
        self.charge()?;
        Ok(match expr {
            Literal(_, value) => Term::Known(value.clone()),
            Read(model_workbench_core::Read::Constant(index)) => Term::Input(
                self.constants
                    .get(*index)
                    .cloned()
                    .ok_or_else(|| unsupported("invalid constant read"))?,
            ),
            #[cfg(all(
                feature = "behavioral-reduction-study",
                feature = "owned-structural-solver"
            ))]
            Read(model_workbench_core::Read::Current(index)) => Term::Bool(
                *self
                    .current
                    .get(*index)
                    .ok_or_else(|| unsupported("invalid state read"))?,
            ),
            Read(model_workbench_core::Read::Binding(index)) => self
                .bindings
                .get(*index)
                .cloned()
                .ok_or_else(|| unsupported("invalid binding read"))?,
            Not(item) => Term::Bool(self.predicate(item)?.negated()),
            And(items) | Or(items) => {
                let inputs = items
                    .iter()
                    .map(|item| self.predicate(item))
                    .collect::<Result<_, _>>()?;
                let gate = if matches!(expr, And(_)) {
                    self.circuit.conjunction(inputs)?
                } else {
                    self.circuit.either(inputs)?
                };
                Term::Bool(gate)
            }
            Eq(left, right) => {
                let left = self.expr(left)?;
                let right = self.expr(right)?;
                Term::Bool(self.equal(&left, &right)?)
            }
            If(condition, yes, no) => {
                let condition = self.predicate(condition)?;
                // Certify both arms before folding a grounded condition.
                let yes = self.expr(yes)?;
                let no = self.expr(no)?;
                match condition {
                    super::circuit::Literal::TRUE => return Ok(yes),
                    super::circuit::Literal::FALSE => return Ok(no),
                    _ => {}
                }
                let yes = boolean(&yes)?;
                let no = boolean(&no)?;
                let left = self.circuit.conjunction(vec![condition, yes])?;
                let right = self.circuit.conjunction(vec![condition.negated(), no])?;
                Term::Bool(self.circuit.either(vec![left, right])?)
            }
            All(sort, body) | Any(sort, body) => {
                let values = self.candidate_budget.values(sort, 1)?;
                let mut branches = Vec::with_capacity(values.len());
                for value in values {
                    self.bindings.push(Term::Known(value));
                    let branch = self.predicate(body);
                    self.bindings.pop();
                    branches.push(branch?);
                }
                Term::Bool(if matches!(expr, All(..)) {
                    self.circuit.conjunction(branches)?
                } else {
                    self.circuit.either(branches)?
                })
            }
            Record(items) => {
                let fields = items
                    .iter()
                    .map(|item| self.expr(item))
                    .collect::<Result<Vec<_>, _>>()?;
                fields
                    .iter()
                    .try_fold(1, |sum, field| add_nodes(sum, field.max_nodes()?))?;
                Term::Fields(fields)
            }
            Get(map, key) => {
                let map = self.expr(map)?;
                let key = self.expr(key)?;
                self.lookup(&map, &key)?
            }
            MakeSet(sort, items) => self.set_literal(sort, items)?,
            Join(left, right, left_columns, right_columns) => {
                let left = self.expr(left)?;
                let right = self.expr(right)?;
                self.join(&left, &right, *left_columns, *right_columns)?
            }
            Contains(set, item) => {
                let set = self.expr(set)?;
                let item = self.expr(item)?;
                Term::Bool(self.contains(&set, &item)?)
            }
            Subset(left, right) => {
                let left = self.expr(left)?;
                let right = self.expr(right)?;
                let mut required = Vec::new();
                for (item, present) in members(&left)? {
                    let present_right = self.contains(&right, &Term::Known(item.clone()))?;
                    required.push(
                        self.circuit
                            .either(vec![present.negated(), present_right])?,
                    );
                }
                Term::Bool(self.circuit.conjunction(required)?)
            }
            Call(args, body) => {
                let args = args
                    .iter()
                    .map(|arg| self.expr(arg))
                    .collect::<Result<_, _>>()?;
                let outer = std::mem::replace(&mut self.bindings, args);
                let result = self.expr(body);
                self.bindings = outer;
                result?
            }
            _ => {
                return Err(unsupported(
                    "expression is outside the certified finite Boolean fragment",
                ));
            }
        })
    }

    fn lookup(&mut self, map: &Term, key: &Term) -> Result<Term, Diagnostic> {
        if let Some(key) = known(key) {
            return lookup(map, &key);
        }
        let boolean_choices;
        let keys = if let Ok(bit) = boolean(key) {
            boolean_choices = [
                (Value::Bool(false), bit.negated()),
                (Value::Bool(true), bit),
            ];
            boolean_choices.as_slice()
        } else if let Term::Input(choice) = key
            && let Choice::OneOf(keys) = choice.as_ref()
        {
            keys.as_slice()
        } else {
            return Err(unsupported(
                "unsupported symbolic total-map key representation",
            ));
        };

        // Input construction requires exactly one atom branch (or makes
        // facts unsatisfiable for an empty domain). Complementary Boolean
        // branches also pick exactly one entry. Reject missing entries.
        let mut terms = Vec::with_capacity(keys.len());
        for (key, selected) in keys {
            self.charge()?;
            let entry = boolean(&lookup(map, key)?)?;
            terms.push(self.circuit.conjunction(vec![*selected, entry])?);
        }
        Ok(Term::Bool(self.circuit.either(terms)?))
    }

    fn equal(&mut self, left: &Term, right: &Term) -> Result<Literal, Diagnostic> {
        self.charge()?;
        if let Some(value) = known(left) {
            return self.equal_known(right, &value);
        }
        if let Some(value) = known(right) {
            return self.equal_known(left, &value);
        }
        if let (Ok(a), Ok(b)) = (boolean(left), boolean(right)) {
            let both_true = self.circuit.conjunction(vec![a, b])?;
            let both_false = self.circuit.conjunction(vec![a.negated(), b.negated()])?;
            return self.circuit.either(vec![both_true, both_false]);
        }
        if let (Term::Fields(a), Term::Fields(b)) = (left, right) {
            if a.len() != b.len() {
                return Err(unsupported("tuple arity mismatch"));
            }
            let terms = a
                .iter()
                .zip(b)
                .map(|(a, b)| self.equal(a, b))
                .collect::<Result<_, _>>()?;
            return self.circuit.conjunction(terms);
        }
        if let Term::Input(choice) = left
            && let Choice::OneOf(values) = choice.as_ref()
        {
            let mut same = Vec::with_capacity(values.len());
            for (value, present) in values {
                let matches = self.equal_known(right, value)?;
                same.push(self.circuit.conjunction(vec![*present, matches])?);
            }
            return self.circuit.either(same);
        }
        Err(unsupported(
            "unsupported equality in the finite Boolean fragment",
        ))
    }

    fn equal_known(&mut self, symbolic: &Term, value: &Value) -> Result<Literal, Diagnostic> {
        self.charge()?;
        if let Some(ground) = known(symbolic) {
            return Ok(truth(&ground == value));
        }
        if let ValueRef::Bool(expected) = value.kind() {
            let literal = boolean(symbolic)?;
            return Ok(if expected { literal } else { literal.negated() });
        }
        if let Term::Fields(fields) = symbolic
            && let ValueRef::Record(values) = value.kind()
        {
            if fields.len() != values.len() {
                return Err(unsupported("tuple arity mismatch"));
            }
            let terms = fields
                .iter()
                .zip(values)
                .map(|(field, value)| self.equal_known(field, value))
                .collect::<Result<_, _>>()?;
            return self.circuit.conjunction(terms);
        }
        if let Term::Input(choice) = symbolic
            && let Choice::OneOf(values) = choice.as_ref()
        {
            return Ok(values
                .iter()
                .find(|(candidate, _)| candidate == value)
                .map_or(Literal::FALSE, |(_, literal)| *literal));
        }
        if let ValueRef::Set(expected) = value.kind()
            && let Term::Input(choice) = symbolic
            && let Choice::Set(rows) = choice.as_ref()
        {
            if expected.iter().any(|row| !rows.contains_key(row)) {
                return Ok(Literal::FALSE);
            }
            let mut terms = Vec::with_capacity(rows.len());
            for (row, present) in rows {
                self.charge()?;
                terms.push(if expected.contains(row) {
                    *present
                } else {
                    present.negated()
                });
            }
            return self.circuit.conjunction(terms);
        }
        Err(unsupported("unsupported equality against a fixed value"))
    }

    fn contains(&mut self, set: &Term, item: &Term) -> Result<Literal, Diagnostic> {
        self.charge()?;
        if let Some(ground) = known(item) {
            let fixed = match set {
                Term::Input(choice) => match choice.as_ref() {
                    Choice::Set(tuples) => {
                        return Ok(tuples.get(&ground).copied().unwrap_or(Literal::FALSE));
                    }
                    Choice::Fixed(value) => Some(value),
                    _ => None,
                },
                Term::Known(value) => Some(value),
                _ => None,
            };
            if let Some(value) = fixed
                && let ValueRef::Set(tuples) = value.kind()
            {
                return Ok(truth(tuples.contains(&ground)));
            }
        }
        let mut matching = Vec::new();
        for (candidate, present) in members(set)? {
            let belongs = self.equal_known(item, candidate)?;
            matching.push(self.circuit.conjunction(vec![present, belongs])?);
        }
        self.circuit.either(matching)
    }
}

fn truth(value: bool) -> Literal {
    if value { Literal::TRUE } else { Literal::FALSE }
}

fn boolean(term: &Term) -> Result<Literal, Diagnostic> {
    match term {
        Term::Bool(literal) => Ok(*literal),
        Term::Input(choice) if matches!(choice.as_ref(), Choice::Boolean(_)) => {
            let Choice::Boolean(literal) = choice.as_ref() else {
                unreachable!()
            };
            Ok(*literal)
        }
        _ => match known(term).as_ref().map(Value::kind) {
            Some(ValueRef::Bool(value)) => Ok(truth(value)),
            _ => Err(unsupported("expected a Boolean expression")),
        },
    }
}

fn known(term: &Term) -> Option<Value> {
    match term {
        Term::Known(value) => Some(value.clone()),
        Term::Fields(fields) => fields
            .iter()
            .map(known)
            .collect::<Option<Vec<_>>>()
            .map(Value::Record),
        Term::Input(choice) => match choice.as_ref() {
            Choice::Fixed(value) => Some(value.clone()),
            _ => None,
        },
        Term::Bool(_) => None,
    }
}

fn members(term: &Term) -> Result<Vec<(&Value, Literal)>, Diagnostic> {
    let fixed = match term {
        Term::Input(choice) => match choice.as_ref() {
            Choice::Set(choices) => {
                return Ok(choices
                    .iter()
                    .map(|(value, &literal)| (value, literal))
                    .collect());
            }
            Choice::Fixed(value) => value,
            _ => return Err(unsupported("expected finite set membership")),
        },
        Term::Known(value) => value,
        _ => return Err(unsupported("expected finite set membership")),
    };
    let ValueRef::Set(values) = fixed.kind() else {
        return Err(unsupported("expected a set"));
    };
    Ok(values.iter().map(|value| (value, Literal::TRUE)).collect())
}

fn lookup(map: &Term, key: &Value) -> Result<Term, Diagnostic> {
    let fixed = match map {
        Term::Input(choice) => match choice.as_ref() {
            Choice::Map(entries) => {
                return entries
                    .get(key)
                    .cloned()
                    .map(Term::Input)
                    .ok_or_else(|| unsupported("total map key is outside its domain"));
            }
            Choice::Fixed(value) => Some(value),
            _ => None,
        },
        Term::Known(value) => Some(value),
        _ => None,
    };
    if let Some(fixed) = fixed
        && let ValueRef::Map(entries) = fixed.kind()
        && let Some(value) = entries.get(key)
    {
        return Ok(Term::Known(value.clone()));
    }
    Err(unsupported("expected a total map and a key in its domain"))
}
