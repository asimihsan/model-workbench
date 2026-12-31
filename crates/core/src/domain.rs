use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::Diagnostic;
use crate::budget::Meter;

/// Maximum materialized nodes in one modeled value.
pub const MAX_VALUE_NODES: usize = 4_096;

/// Finite domains are ordered by declaration and then by component ordinals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sort {
    Bool,
    Atom {
        name: Arc<str>,
        size: usize,
    },
    Record(Vec<Sort>),
    Set(Box<Sort>),
    Map(Box<Sort>, Box<Sort>),
    Seq(Box<Sort>, usize),
    /// Arithmetic values used by expressions, never an enumeration axis.
    Nat,
}

pub use crate::value::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainError {
    Unbounded,
    CardinalityOverflow,
    MaterializationLimit,
}

fn power(base: usize, exponent: usize) -> Result<usize, DomainError> {
    match (base, exponent) {
        (_, 0) => Ok(1),
        (0 | 1, _) => Ok(base),
        (_, n) if n >= usize::BITS as usize => Err(DomainError::CardinalityOverflow),
        _ => base
            .checked_pow(exponent as u32)
            .ok_or(DomainError::CardinalityOverflow),
    }
}

impl Sort {
    pub(crate) fn register(
        &self,
        scope: &mut BTreeMap<Arc<str>, usize>,
    ) -> Result<(), crate::Diagnostic> {
        self.register_with(scope, &mut |_| {})
    }

    /// Observe field shapes during mandatory scope registration, including
    /// nested fields. Observers cannot prune the walk or hide scope errors.
    pub(crate) fn register_with(
        &self,
        scope: &mut BTreeMap<Arc<str>, usize>,
        visit: &mut impl FnMut(&Self),
    ) -> Result<(), crate::Diagnostic> {
        visit(self);
        match self {
            Self::Atom { name, size } => {
                if let Some(previous) = scope.insert(Arc::clone(name), *size)
                    && previous != *size
                {
                    return Err(crate::Diagnostic::ConflictingScope);
                }
            }
            Self::Record(fields) => {
                for field in fields {
                    field.register_with(scope, visit)?;
                }
            }
            Self::Map(key, value) => {
                key.register_with(scope, visit)?;
                value.register_with(scope, visit)?;
            }
            Self::Set(item) | Self::Seq(item, _) => item.register_with(scope, visit)?,
            Self::Bool | Self::Nat => {}
        }
        Ok(())
    }

    /// Upper bound on materialized value nodes independent of ordinal width.
    pub fn maximum_value_nodes(&self) -> Option<usize> {
        let add = |a: usize, b: usize| a.checked_add(b).filter(|n| *n <= crate::MAX_VALUE_NODES);
        let collection = |count: usize, entry: usize| add(1, count.checked_mul(entry)?);
        match self {
            Sort::Bool | Sort::Atom { .. } | Sort::Nat => Some(1),
            Sort::Record(fields) => fields
                .iter()
                .try_fold(1, |sum, field| add(sum, field.maximum_value_nodes()?)),
            Sort::Set(item) => {
                let count = item.width().ok()?;
                if count == 0 {
                    Some(1)
                } else {
                    collection(count, item.maximum_value_nodes()?)
                }
            }
            Sort::Map(keys, values) => {
                let count = keys.width().ok()?;
                if count == 0 {
                    Some(1)
                } else {
                    collection(
                        count,
                        add(keys.maximum_value_nodes()?, values.maximum_value_nodes()?)?,
                    )
                }
            }
            Sort::Seq(item, capacity) => {
                if *capacity == 0 {
                    Some(1)
                } else {
                    collection(*capacity, item.maximum_value_nodes()?)
                }
            }
        }
    }

    pub fn width(&self) -> Result<usize, DomainError> {
        use DomainError::CardinalityOverflow as Overflow;
        match self {
            Self::Bool => Ok(2),
            Self::Atom { size, .. } => Ok(*size),
            Self::Nat => Err(DomainError::Unbounded),
            Self::Record(fields) => {
                let mut product = Ok(1usize);
                for field in fields {
                    match field.width() {
                        Ok(0) => return Ok(0),
                        width => {
                            product = product.and_then(|n| n.checked_mul(width?).ok_or(Overflow));
                        }
                    }
                }
                product
            }
            Self::Set(item) => power(2, item.width()?),
            Self::Map(key, value) => {
                let keys = key.width();
                if keys == Ok(0) {
                    return Ok(1);
                }
                let values = value.width();
                // A nonempty key domain into the empty domain has no maps,
                // even when the number of keys cannot be represented.
                if values == Ok(0) {
                    return Ok(0);
                }
                let keys = keys?;
                power(values?, keys)
            }
            Self::Seq(_, 0) => Ok(1),
            Self::Seq(item, cap) => {
                let width = item.width()?;
                match width {
                    0 => Ok(1),
                    1 => cap.checked_add(1).ok_or(Overflow),
                    _ => (0..=*cap).try_fold(0usize, |sum, length| {
                        sum.checked_add(power(width, length)?).ok_or(Overflow)
                    }),
                }
            }
        }
    }

    pub(crate) fn axis_width(&self) -> Result<usize, DomainError> {
        let width = self.width()?;
        if u32::try_from(width).is_err() {
            return Err(DomainError::CardinalityOverflow);
        }
        self.maximum_nodes(width)?;
        Ok(width)
    }

    fn maximum_nodes(&self, width: usize) -> Result<usize, DomainError> {
        if width == 0 {
            return Ok(0);
        }
        let add = |left: usize, right: usize| {
            left.checked_add(right)
                .filter(|&nodes| nodes <= MAX_VALUE_NODES)
                .ok_or(DomainError::MaterializationLimit)
        };
        let collection = |entries: usize, entry_nodes: usize| {
            entries
                .checked_mul(entry_nodes)
                .ok_or(DomainError::MaterializationLimit)
                .and_then(|nodes| add(1, nodes))
        };
        match self {
            Self::Bool | Self::Atom { .. } | Self::Nat => Ok(1),
            Self::Record(fields) => fields.iter().try_fold(1, |sum, field| {
                add(sum, field.maximum_nodes(field.width()?)?)
            }),
            Self::Set(item) => {
                let width = item.width()?;
                collection(width, item.maximum_nodes(width)?)
            }
            Self::Map(key, item) => {
                let keys = key.width()?;
                if keys == 0 {
                    return Ok(1);
                }
                collection(
                    keys,
                    add(key.maximum_nodes(keys)?, item.maximum_nodes(item.width()?)?)?,
                )
            }
            Self::Seq(_, 0) => Ok(1),
            Self::Seq(item, cap) => collection(*cap, item.maximum_nodes(item.width()?)?),
        }
    }

    pub(crate) fn accepts(&self, value: &Value) -> bool {
        match (self, value.kind()) {
            (Self::Bool, crate::ValueRef::Bool(_)) | (Self::Nat, crate::ValueRef::Nat(_)) => true,
            (Self::Atom { name, size }, crate::ValueRef::Atom(actual, index)) => {
                name == actual && index < *size
            }
            (Self::Record(fields), crate::ValueRef::Record(values)) => {
                fields.len() == values.len() && fields.iter().zip(values).all(|(t, v)| t.accepts(v))
            }
            (Self::Set(item), crate::ValueRef::Set(values)) => {
                values.iter().all(|v| item.accepts(v))
            }
            (Self::Seq(item, cap), crate::ValueRef::Seq(values)) => {
                values.len() <= *cap && values.iter().all(|v| item.accepts(v))
            }
            (Self::Map(key, item), crate::ValueRef::Map(values)) => {
                key.width() == Ok(values.len())
                    && values
                        .iter()
                        .all(|(k, v)| key.accepts(k) && item.accepts(v))
            }
            _ => false,
        }
    }

    // Called only for a checked, in-range ordinal.
    /// Decode using only the reference representation; physical layouts call this
    /// path so layout construction cannot recursively request another layout.
    pub(crate) fn decode(
        &self,
        ordinal: usize,
        meter: Option<&Meter>,
    ) -> Result<Value, Diagnostic> {
        self.decode_generic(ordinal, meter)
    }

    // Keep the storage shim visible to callers; scalar decoding needs no
    // aggregate-value call boundary beyond the original decoder.
    #[inline(always)]
    pub(crate) fn decode_with_storage(
        &self,
        ordinal: usize,
        meter: Option<&Meter>,
        storage: &crate::expression::StorageContext,
    ) -> Result<Value, Diagnostic> {
        let value = self.decode_generic(ordinal, meter)?;
        Ok(storage.pack(value, self))
    }

    pub(crate) fn decode_generic(
        &self,
        mut index: usize,
        meter: Option<&Meter>,
    ) -> Result<Value, Diagnostic> {
        if let Some(meter) = meter {
            meter.charge()?;
        }
        fn digit(index: &mut usize, width: usize) -> usize {
            let part = *index % width;
            *index /= width;
            part
        }
        Ok(match self {
            Self::Bool => Value::Bool(index != 0),
            Self::Atom { name, .. } => Value::Atom(Arc::clone(name), index),
            Self::Record(fields) => {
                let mut values = fields
                    .iter()
                    .rev()
                    .map(|t| t.decode(digit(&mut index, t.width()?), meter))
                    .collect::<Result<Vec<_>, _>>()?;
                values.reverse();
                Value::Record(values)
            }
            Self::Set(item) => {
                let mut values = BTreeSet::new();
                for ordinal in 0..item.width()? {
                    if let Some(meter) = meter {
                        meter.charge()?;
                    }
                    if index & (1 << ordinal) != 0 {
                        values.insert(item.decode(ordinal, meter)?);
                    }
                }
                Value::Set(values)
            }
            Self::Map(key, item) => Value::Map(
                (0..key.width()?)
                    .rev()
                    .map(|n| {
                        Ok((
                            key.decode(n, meter)?,
                            item.decode(digit(&mut index, item.width()?), meter)?,
                        ))
                    })
                    .collect::<Result<_, Diagnostic>>()?,
            ),
            Self::Seq(_, 0) => Value::Seq(Vec::new()),
            Self::Seq(item, _) => {
                let width = item.width()?;
                let mut length = 0;
                loop {
                    if let Some(meter) = meter {
                        meter.charge()?;
                    }
                    let block = power(width, length)?;
                    if index < block {
                        break;
                    }
                    index -= block;
                    length += 1;
                }
                let mut values = (0..length)
                    .map(|_| item.decode(digit(&mut index, width), meter))
                    .collect::<Result<Vec<_>, _>>()?;
                values.reverse();
                Value::Seq(values)
            }
            Self::Nat => return Err(DomainError::Unbounded.into()),
        })
    }
}

/// Validate each modeled value independently of the other tuple positions.
pub(crate) fn axis_widths(sorts: &[Sort]) -> Result<Vec<usize>, DomainError> {
    sorts.iter().map(Sort::axis_width).collect()
}
