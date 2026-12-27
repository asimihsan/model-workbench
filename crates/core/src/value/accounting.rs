//! Logical node accounting follows canonical contents for every physical backend.
//! Keep each original charge and size check; storage must not change cutoffs.
#[cfg(test)]
use super::SetValue;
use super::{Repr, Value};
use crate::{
    Diagnostic, Meter,
    domain::{DomainError, MAX_VALUE_NODES},
};

impl Value {
    /// Count logical nodes, or return a materialization error past the value cap.
    pub fn logical_nodes(&self) -> Result<usize, Diagnostic> {
        let mut nodes = 0;
        self.account_nodes(&mut nodes, None)?;
        Ok(nodes)
    }

    /// Charge and count each node, stopping before walking an oversized value.
    #[inline]
    pub(crate) fn account_nodes(
        &self,
        nodes: &mut usize,
        meter: Option<&Meter>,
    ) -> Result<(), Diagnostic> {
        if *nodes >= MAX_VALUE_NODES {
            return Err(DomainError::MaterializationLimit.into());
        }
        if let Some(meter) = meter {
            meter.charge()?;
        }
        *nodes += 1;
        if self.is_scalar() {
            return Ok(());
        }
        self.account_children(nodes, meter)
    }

    #[inline(never)]
    fn account_children(&self, nodes: &mut usize, meter: Option<&Meter>) -> Result<(), Diagnostic> {
        match &self.0 {
            Repr::Record(values) | Repr::Seq(values) => {
                for value in values {
                    value.account_nodes(nodes, meter)?;
                }
            }
            Repr::Set(values) => {
                for value in values {
                    value.account_nodes(nodes, meter)?;
                }
            }
            Repr::Map(values) => {
                for (key, value) in values {
                    key.account_nodes(nodes, meter)?;
                    value.account_nodes(nodes, meter)?;
                }
            }
            Repr::DenseMap(map) => {
                for (key, value) in map.domain.keys.as_slice().iter().zip(map.values.iter()) {
                    key.account_nodes(nodes, meter)?;
                    value.account_nodes(nodes, meter)?;
                }
            }
            #[cfg(test)]
            Repr::DenseSet(values) => {
                for value in SetValue::borrow_dense(values) {
                    value.account_nodes(nodes, meter)?;
                }
            }
            Repr::Bool(_) | Repr::Atom(..) | Repr::Nat(_) => {}
        }
        Ok(())
    }
}
