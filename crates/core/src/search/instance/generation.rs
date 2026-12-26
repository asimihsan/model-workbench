//! Typed streaming generation plans. Ordinals retain the generic traversal order.
use crate::{Diagnostic, DomainError, Expr, Meter, Read, Sort, Value};
use constraint_solver_finite_search::dag::{DagPrefix, DagPrefixError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GenerationMode {
    #[default]
    Auto,
    Generic,
    Structured,
}

pub(super) struct GenerationPlan {
    pub widths: Vec<usize>,
    ends: Vec<usize>,
    relations: Vec<(usize, usize, DagPrefix)>,
}
impl GenerationPlan {
    pub fn compile(
        sorts: &[Sort],
        fixed: &[Option<Value>],
        facts: &[Expr],
        widths: &[usize],
        meter: &Meter,
    ) -> Result<Option<Self>, Diagnostic> {
        let mut eligible = Vec::new();
        for fact in facts {
            match fact {
                Expr::Acyclic(arg) => {
                    let Expr::Read(Read::Constant(index)) = arg.as_ref() else {
                        break;
                    };
                    meter.charge()?;
                    if fixed[*index].is_none() {
                        eligible.push(*index);
                    }
                }
                Expr::AllDistinct(args)
                    if args
                        .iter()
                        .all(|arg| matches!(arg, Expr::Read(Read::Constant(_)))) =>
                {
                    meter.charge()?;
                }
                _ => break,
            }
        }
        if eligible.is_empty() {
            return Ok(None);
        }
        // An empty product uses the single zero-width sentinel rather than
        // one width per declaration. No candidate can enter this plan, even
        // when another domain would be too large to enumerate on its own.
        if widths.contains(&0) {
            return Ok(Some(Self {
                widths: vec![0],
                ends: Vec::new(),
                relations: Vec::new(),
            }));
        }
        let mut result = Self {
            widths: Vec::new(),
            ends: Vec::new(),
            relations: Vec::new(),
        };
        let mut axis = 0;
        for (index, (sort, value)) in sorts.iter().zip(fixed).enumerate() {
            meter.charge()?;
            if value.is_some() {
                continue;
            }
            if eligible.contains(&index) {
                let Sort::Set(edge) = sort else {
                    return Err(Diagnostic::TypeMismatch);
                };
                let Sort::Record(fields) = edge.as_ref() else {
                    return Err(Diagnostic::TypeMismatch);
                };
                let [Sort::Atom { size, .. }, _] = fields.as_slice() else {
                    return Err(Diagnostic::TypeMismatch);
                };
                let bits = size.checked_mul(*size).ok_or(Diagnostic::InvalidRead)?;
                let start = result.widths.len();
                for _ in 0..bits {
                    meter.charge()?;
                    result.widths.push(2);
                }
                let graph = DagPrefix::new(*size).map_err(|_| Diagnostic::InvalidRead)?;
                result.relations.push((start, bits, graph));
            } else {
                result.widths.push(widths[axis]);
            }
            result.ends.push(result.widths.len());
            axis += 1;
        }
        Ok(Some(result))
    }
    pub fn reject(&mut self, digits: &[usize], meter: &Meter) -> Result<Option<usize>, Diagnostic> {
        for (start, bits, graph) in &mut self.relations {
            if let Some(prefix) = graph
                .check(&digits[*start..*start + *bits], || meter.charge())
                .map_err(|e| match e {
                    DagPrefixError::Charge(error) => error,
                    _ => Diagnostic::InvalidRead,
                })?
            {
                for _ in 0..=self.widths.len() {
                    meter.charge()?;
                }
                return Ok(Some(*start + prefix));
            }
        }
        Ok(None)
    }
    pub fn ordinals(&self, digits: &[usize], meter: &Meter) -> Result<Vec<usize>, Diagnostic> {
        let mut start = 0;
        self.ends
            .iter()
            .map(|&end| {
                let mut ordinal = 0usize;
                for &digit in &digits[start..end] {
                    meter.charge()?;
                    ordinal = ordinal
                        .checked_mul(2)
                        .and_then(|n| n.checked_add(digit))
                        .ok_or(Diagnostic::InvalidRead)?;
                }
                // Ordinary axes have one digit with their original (nonbinary) width.
                start = end;
                Ok(ordinal)
            })
            .collect()
    }
    pub fn prefix(&self, original: usize) -> usize {
        if original == 0 {
            0
        } else {
            self.ends[original - 1]
        }
    }
}

pub(super) fn generation_widths<'a>(
    sorts: impl Iterator<Item = (usize, &'a Sort)>,
) -> Result<Vec<usize>, (usize, DomainError)> {
    let mut widths = Vec::new();
    let mut first_error = None;
    for (constant, sort) in sorts {
        match sort.axis_width() {
            // The visitor makes no callback for an empty axis, so the widths of
            // every other axis are irrelevant to this empty product.
            Ok(0) => return Ok(vec![0]),
            Ok(width) => widths.push(width),
            Err(error) => {
                first_error.get_or_insert((constant, error));
            }
        }
    }
    first_error.map_or(Ok(widths), Err)
}
