//! Typed fixed-scenario Boolean safety inputs and independent semantic checks.
use super::{Action, Bound, CheckedTemplate, Query, State, Step};
use crate::{Diagnostic, Expr, Meter, Sort, Value, ValueKind, ValueRef};

const STATE_LIMIT: usize = 32;
const ACTION_LIMIT: usize = 128;
const CONSTANT_LIMIT: usize = 64;
const PARAMETER_LIMIT: usize = 16;

pub enum BooleanSafetyAdmission<'a> {
    Ready(BooleanSafety<'a>),
    Unsupported,
    NoInstance,
}

/// An admitted Boolean model. The expressions still need to be lowered by a
/// backend that certifies totality over every input, including unreachable states.
pub struct BooleanSafety<'a> {
    template: &'a CheckedTemplate,
    invariant: &'a Expr,
    constants: Vec<Value>,
}

impl CheckedTemplate {
    pub fn admit_boolean_safety<'a>(
        &'a self,
        query: &'a Query,
        meter: &Meter,
    ) -> Result<BooleanSafetyAdmission<'a>, Diagnostic> {
        let Query::Invariant(invariant) = query else {
            return Ok(BooleanSafetyAdmission::Unsupported);
        };
        if cfg!(feature = "branch-observation-study")
            || self.variables.len() > STATE_LIMIT
            || self.actions.len() > ACTION_LIMIT
            || self.static_part.fixed.len() > CONSTANT_LIMIT
        {
            return Ok(BooleanSafetyAdmission::Unsupported);
        }
        for sort in self.variables.iter().chain(&self.static_part.sorts) {
            meter.charge()?;
            if *sort != Sort::Bool {
                return Ok(BooleanSafetyAdmission::Unsupported);
            }
        }
        for action in &self.actions {
            meter.charge()?;
            if !matches!(action.step, Step::Update { .. })
                || action.parameters.len() > PARAMETER_LIMIT
            {
                return Ok(BooleanSafetyAdmission::Unsupported);
            }
            for sort in &action.parameters {
                meter.charge()?;
                if *sort != Sort::Bool {
                    return Ok(BooleanSafetyAdmission::Unsupported);
                }
            }
        }
        let mut constants = Vec::new();
        for fixed in &self.static_part.fixed {
            meter.charge()?;
            let Some(ValueRef::Bool(value)) = fixed.as_ref().map(Value::kind) else {
                return Ok(BooleanSafetyAdmission::Unsupported);
            };
            constants.push(Value::Bool(value));
        }
        self.check_query_metered(query, Some(meter))?;
        self.execution.charge(meter)?;
        if !self.bind(&constants).admissible_instance(meter)? {
            return Ok(BooleanSafetyAdmission::NoInstance);
        }
        Ok(BooleanSafetyAdmission::Ready(BooleanSafety {
            template: self,
            invariant,
            constants,
        }))
    }
}

impl BooleanSafety<'_> {
    pub fn state_width(&self) -> usize {
        self.template.variables.len()
    }

    pub fn constants(&self) -> &[Value] {
        &self.constants
    }

    pub fn initial_expression(&self) -> &Expr {
        &self.template.init
    }

    pub fn invariant_expression(&self) -> &Expr {
        self.invariant
    }

    pub fn actions(&self) -> &[Action] {
        &self.template.actions
    }

    /// Re-evaluate the source-level initialization predicate on a decoded assignment.
    pub fn admits_initial(&self, bits: &[bool], meter: &Meter) -> Result<bool, Diagnostic> {
        self.evaluate(self.initial_expression(), bits, meter)
    }

    /// Re-evaluate the selected invariant on any decoded assignment.
    pub fn holds(&self, bits: &[bool], meter: &Meter) -> Result<bool, Diagnostic> {
        self.evaluate(self.invariant, bits, meter)
    }

    fn evaluate(
        &self,
        expression: &Expr,
        bits: &[bool],
        meter: &Meter,
    ) -> Result<bool, Diagnostic> {
        let state = bool_values(bits, self.state_width(), meter)?;
        let bound = self.bind(meter)?;
        expression.predicate(&mut bound.context(&state, &[], &[], Some(meter)))
    }

    fn bind(&self, meter: &Meter) -> Result<Bound<'_>, Diagnostic> {
        if !meter.try_charge(self.constants.len() as u64) {
            return Err(Diagnostic::WorkLimit);
        }
        Ok(self.template.bind(&self.constants))
    }

    /// Evaluate a named grounded action in the original source frame.
    /// A disabled action has no target. Unwritten slots retain their values.
    pub fn successor(
        &self,
        action: usize,
        bits: &[bool],
        arguments: &[bool],
        meter: &Meter,
    ) -> Result<Option<Vec<bool>>, Diagnostic> {
        meter.charge()?;
        let action = self.actions().get(action).ok_or(Diagnostic::InvalidRead)?;
        let Step::Update { guard, writes } = &action.step else {
            return Err(Diagnostic::InvalidRead);
        };
        let source = bool_values(bits, self.state_width(), meter)?;
        let arguments = bool_values(arguments, action.parameters.len(), meter)?;
        let bound = self.bind(meter)?;
        bound
            .update(
                &source,
                &arguments,
                &action.parameters,
                guard,
                writes,
                Some(meter),
            )?
            .map(|target| {
                target
                    .into_iter()
                    .map(|value| {
                        meter.charge()?;
                        match value.into_kind() {
                            ValueKind::Bool(value) => Ok(value),
                            _ => Err(Diagnostic::TypeMismatch),
                        }
                    })
                    .collect()
            })
            .transpose()
    }
}

fn bool_values(bits: &[bool], width: usize, meter: &Meter) -> Result<State, Diagnostic> {
    if bits.len() != width {
        return Err(Diagnostic::InvalidLiteral);
    }
    if !meter.try_charge(width as u64) {
        return Err(Diagnostic::WorkLimit);
    }
    Ok(bits.iter().copied().map(Value::Bool).collect())
}
