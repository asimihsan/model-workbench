//! Bounded, shared Boolean circuit lowering for finite structural queries.

use std::collections::BTreeMap;
#[cfg(all(
    feature = "behavioral-reduction-study",
    feature = "owned-structural-solver"
))]
use std::{cell::Cell, rc::Rc};

use crate::{Diagnostic, DiagnosticKind};

/// Positive literals represent input or gate variables. Zero is reserved
/// for DIMACS termination and cannot be constructed here.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Literal(i32);

impl Literal {
    pub(super) const TRUE: Self = Self(1);
    pub(super) const FALSE: Self = Self(-1);

    pub(super) fn negated(self) -> Self {
        Self(-self.0)
    }

    pub(super) fn signed(self) -> i32 {
        self.0
    }
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub variables: u32,
    pub clauses: usize,
    pub literal_occurrences: usize,
    pub clause_width: usize,
}

#[derive(Debug)]
pub(super) struct Clauses {
    pub variables: u32,
    pub clauses: Vec<Vec<Literal>>,
    pub literal_occurrences: usize,
}

pub(super) struct Circuit {
    limits: Limits,
    formula: Clauses,
    conjunctions: BTreeMap<Vec<Literal>, Literal>,
    #[cfg(all(
        feature = "behavioral-reduction-study",
        feature = "owned-structural-solver"
    ))]
    work: Option<Rc<Cell<u64>>>,
}

impl Circuit {
    pub(super) fn new(limits: Limits) -> Result<Self, Diagnostic> {
        let mut circuit = Self {
            limits,
            formula: Clauses {
                variables: 0,
                clauses: Vec::new(),
                literal_occurrences: 0,
            },
            conjunctions: BTreeMap::new(),
            #[cfg(all(
                feature = "behavioral-reduction-study",
                feature = "owned-structural-solver"
            ))]
            work: None,
        };
        let truth = circuit.variable()?;
        debug_assert_eq!(truth, Literal::TRUE);
        circuit.assert(truth)?;
        Ok(circuit)
    }

    #[cfg(all(
        feature = "behavioral-reduction-study",
        feature = "owned-structural-solver"
    ))]
    pub(super) fn set_work_limit(&mut self, work: Rc<Cell<u64>>) -> Result<(), Diagnostic> {
        self.work = Some(work);
        // Account for the truth variable and its unit clause created by new().
        self.charge_lowering(3)
    }

    #[cfg(all(
        feature = "behavioral-reduction-study",
        feature = "owned-structural-solver"
    ))]
    pub(super) fn charge_lowering(&self, cost: u64) -> Result<(), Diagnostic> {
        if let Some(work) = &self.work {
            work.set(
                work.get()
                    .checked_sub(cost)
                    .ok_or_else(|| cutoff("lowering work"))?,
            );
        }
        Ok(())
    }

    pub(super) fn variable(&mut self) -> Result<Literal, Diagnostic> {
        let next = self
            .formula
            .variables
            .checked_add(1)
            .ok_or_else(|| cutoff("variables"))?;
        if next > self.limits.variables || next > i32::MAX as u32 {
            return Err(cutoff("variables"));
        }
        #[cfg(all(
            feature = "behavioral-reduction-study",
            feature = "owned-structural-solver"
        ))]
        self.charge_lowering(1)?;
        self.formula.variables = next;
        Ok(Literal(next as i32))
    }

    pub(super) fn assert(&mut self, literal: Literal) -> Result<(), Diagnostic> {
        self.reserve_clauses(1, 1, 1)?;
        #[cfg(all(
            feature = "behavioral-reduction-study",
            feature = "owned-structural-solver"
        ))]
        self.charge_lowering(2)?;
        self.formula.clauses.push(vec![literal]);
        self.formula.literal_occurrences += 1;
        Ok(())
    }

    pub(super) fn either(&mut self, literals: Vec<Literal>) -> Result<Literal, Diagnostic> {
        self.conjunction(literals.into_iter().map(Literal::negated).collect())
            .map(Literal::negated)
    }

    pub(super) fn conjunction(
        &mut self,
        mut literals: Vec<Literal>,
    ) -> Result<Literal, Diagnostic> {
        #[cfg(all(
            feature = "behavioral-reduction-study",
            feature = "owned-structural-solver"
        ))]
        {
            let len = literals.len() as u64;
            self.charge_lowering(len.saturating_mul(4 + 2 * u64::from(len.max(1).ilog2())))?;
        }
        literals.retain(|literal| *literal != Literal::TRUE);
        literals.sort_unstable();
        literals.dedup();
        if literals.binary_search(&Literal::FALSE).is_ok()
            || literals
                .iter()
                .any(|literal| literals.binary_search(&literal.negated()).is_ok())
        {
            return Ok(Literal::FALSE);
        }
        match literals.as_slice() {
            [] => return Ok(Literal::TRUE),
            [literal] => return Ok(*literal),
            _ => {}
        }
        if let Some(&gate) = self.conjunctions.get(&literals) {
            return Ok(gate);
        }
        let width = literals
            .len()
            .checked_add(1)
            .ok_or_else(|| cutoff("clause width"))?;
        let occurrences = literals
            .len()
            .checked_mul(2)
            .and_then(|count| count.checked_add(width))
            .ok_or_else(|| cutoff("literal occurrences"))?;
        // Check every limit before adding the gate or any of its clauses.
        self.reserve_clauses(width, occurrences, width)?;
        #[cfg(all(
            feature = "behavioral-reduction-study",
            feature = "owned-structural-solver"
        ))]
        self.charge_lowering(width as u64 + occurrences as u64)?;
        let gate = self.variable()?;
        for &literal in &literals {
            self.formula.clauses.push(vec![gate.negated(), literal]);
        }
        let clause = std::iter::once(gate).chain(literals.iter().map(|literal| literal.negated()));
        self.formula.clauses.push(clause.collect());
        self.formula.literal_occurrences += occurrences;
        self.conjunctions.insert(literals, gate);
        Ok(gate)
    }

    pub(super) fn finish(self) -> Clauses {
        self.formula
    }

    fn reserve_clauses(
        &self,
        clauses: usize,
        occurrences: usize,
        width: usize,
    ) -> Result<(), Diagnostic> {
        if width > self.limits.clause_width {
            return Err(cutoff("clause width"));
        }
        if clauses > self.limits.clauses - self.formula.clauses.len() {
            return Err(cutoff("clauses"));
        }
        if occurrences > self.limits.literal_occurrences - self.formula.literal_occurrences {
            return Err(cutoff("literal occurrences"));
        }
        Ok(())
    }
}

fn cutoff(resource: &str) -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        format!("finite Boolean lowering exceeds its {resource} limit"),
    )
}
