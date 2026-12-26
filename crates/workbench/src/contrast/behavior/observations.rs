//! Bounded observations over aligned positions of the selected witness.

use model_workbench_core as core;
use serde::Serialize;

use crate::{Diagnostic, DiagnosticKind, elaborate::Selection};

use super::{
    BehaviorValueDifference,
    differences::{CHANGE_BYTE_LIMIT, sample_difference},
    stage_error,
};

const MAX_VARIABLES: usize = 16;

#[derive(Debug, Serialize)]
pub struct BehaviorObservations {
    /// Number of positions in the saved schedule, including its initial state.
    pub scheduled_states: usize,
    /// Complete aligned positions compared from state zero.
    pub compared_states: usize,
    pub variables: Vec<BehaviorObservable>,
    #[serde(skip)]
    indices: Vec<usize>,
    #[serde(skip)]
    sample_bytes: usize,
}

#[derive(Debug, Serialize)]
pub struct BehaviorObservable {
    pub name: String,
    pub differing_states: usize,
    pub first_different_state: Option<usize>,
    /// Null if the initial state could not be compared.
    pub last_state_differs: Option<bool>,
    /// A bounded sample of the first difference, when its values fit.
    pub first_difference: Option<BehaviorValueDifference>,
}

impl BehaviorObservations {
    pub(super) fn select(
        names: &[String],
        available: &[String],
    ) -> Result<Option<Self>, Diagnostic> {
        if names.is_empty() {
            return Ok(None);
        }
        if names.len() > MAX_VARIABLES {
            return Err(input(format!("observe at most {MAX_VARIABLES} variables")));
        }
        let mut indices = Vec::new();
        let mut variables = Vec::new();
        for name in names {
            let index = available
                .iter()
                .position(|variable| variable == name)
                .ok_or_else(|| input(format!("unknown observed variable {name:?}")))?;
            if indices.contains(&index) {
                return Err(input(format!("duplicate observed variable {name:?}")));
            }
            indices.push(index);
            variables.push(BehaviorObservable {
                name: name.clone(),
                differing_states: 0,
                first_different_state: None,
                last_state_differs: None,
                first_difference: None,
            });
        }
        Ok(Some(Self {
            scheduled_states: 0,
            compared_states: 0,
            variables,
            indices,
            sample_bytes: CHANGE_BYTE_LIMIT - 128,
        }))
    }

    pub(super) fn observe(
        &mut self,
        index: usize,
        selected: &Selection,
        baseline: &core::State,
        alternative: &core::State,
        meter: &core::Meter,
    ) -> Result<(), Diagnostic> {
        debug_assert_eq!(index, self.compared_states);
        // A cutoff must leave all variables compared over the same positions.
        for _ in &self.indices {
            meter
                .charge()
                .map_err(|error| stage_error(error.into(), meter))?;
        }
        for (&variable, row) in self.indices.iter().zip(&mut self.variables) {
            let a = &baseline[variable];
            let b = &alternative[variable];
            let differs = a != b;
            row.last_state_differs = Some(differs);
            if !differs {
                continue;
            }
            row.differing_states += 1;
            if row.first_different_state.is_none() {
                row.first_different_state = Some(index);
                row.first_difference =
                    sample_difference(selected, &row.name, a, b, &mut self.sample_bytes);
            }
        }
        self.compared_states += 1;
        Ok(())
    }
}

fn input(message: String) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
