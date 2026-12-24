#[cfg(test)]
use super::{
    SetValue,
    set::{DenseSet, SetStorage},
};
use super::{Value, ValueKind};
use crate::{Sort, storage::LayoutRegistry};
use std::collections::{BTreeMap, BTreeSet};
impl Value {
    /// Pack only fully valid values; no logical charge or new diagnostic is introduced.
    pub(crate) fn pack(self, sort: &Sort, registry: &mut LayoutRegistry) -> Self {
        // Failed promotion leaves existing set contents intact, including valid
        // mixed descendants from public callers. No validation or layout needed.
        if matches!((&self.0, sort), (super::Repr::Set(_), Sort::Set(_)))
            && !registry.dense_sets_enabled()
        {
            return self;
        }
        // Certificates describe recursively packed contents, never modeled work.
        // Updates retain certificates only for independently packed replacements.
        match (&self.0, sort) {
            (super::Repr::DenseMap(map), Sort::Map(keys, item))
                if map.domain.sort == **keys && map.packed_item.as_deref() == Some(item) =>
            {
                return self;
            }
            #[cfg(test)]
            (super::Repr::DenseSet(set), Sort::Set(item)) if set.domain.sort == **item => {
                return self;
            }
            _ => {}
        }
        if !sort.accepts(&self) {
            return self;
        }
        match (sort, self.into_kind()) {
            (Sort::Map(keys, item), ValueKind::Map(entries)) => {
                let Some(domain) = registry.domain(keys) else {
                    return Self::from_map(entries);
                };
                let mut builder = super::MapBuilder::new(Some(domain));
                for (key, value) in entries {
                    builder.insert(key, value.pack(item, registry));
                }
                let mut packed = Self::from_map(builder.finish());
                if let super::Repr::DenseMap(map) = &mut packed.0 {
                    map.packed_item = Some(std::sync::Arc::new((**item).clone()));
                }
                packed
            }
            #[cfg(not(test))]
            (Sort::Set(_), ValueKind::Set(entries)) => Self::from_set(entries),
            #[cfg(test)]
            (Sort::Set(item), ValueKind::Set(entries)) => {
                if entries.is_empty() || !registry.dense_sets_enabled() {
                    return Self::from_set(entries);
                }
                let Some(domain) = registry.domain(item) else {
                    return Self::from_set(entries);
                };
                let width = domain.keys.as_slice().len();
                if width > 256 && entries.len().saturating_mul(16) < width {
                    return Self::from_set(entries);
                }
                let len = entries.len();
                let mut words = vec![0u64; width.div_ceil(64)];
                for value in entries.iter() {
                    let Some(i) = domain.index(value) else {
                        return Self::from_set(entries);
                    };
                    words[i / 64] |= 1 << (i % 64);
                }
                Self::from_set(SetValue(SetStorage::Dense(Box::new(DenseSet {
                    domain,
                    words: words.into_boxed_slice(),
                    len,
                }))))
            }
            (Sort::Record(sorts), ValueKind::Record(values)) => Self::Record(
                values
                    .into_iter()
                    .zip(sorts)
                    .map(|(v, t)| v.pack(t, registry))
                    .collect(),
            ),
            (Sort::Seq(item, _), ValueKind::Seq(values)) => {
                Self::Seq(values.into_iter().map(|v| v.pack(item, registry)).collect())
            }
            (_, kind) => Self::from_kind(kind),
        }
    }
    pub(crate) fn into_generic(self) -> Self {
        if !self.has_dense_storage() {
            return self;
        }
        match self.into_kind() {
            ValueKind::Map(entries) => Self::Map(
                entries
                    .into_iter()
                    .map(|(k, v)| (k.into_generic(), v.into_generic()))
                    .collect::<BTreeMap<_, _>>(),
            ),
            ValueKind::Set(entries) => Self::Set(
                entries
                    .into_iter()
                    .map(Value::into_generic)
                    .collect::<BTreeSet<_>>(),
            ),
            ValueKind::Record(values) => {
                Self::Record(values.into_iter().map(Value::into_generic).collect())
            }
            ValueKind::Seq(values) => {
                Self::Seq(values.into_iter().map(Value::into_generic).collect())
            }
            kind => Self::from_kind(kind),
        }
    }
    /// Conservative proof used only to retain an existing packing certificate.
    /// Generic nonempty collections may be eligible for packing, so reject them.
    pub(super) fn packed_for(&self, sort: &Sort) -> bool {
        match (&self.0, sort) {
            (super::Repr::Bool(_), Sort::Bool) | (super::Repr::Nat(_), Sort::Nat) => true,
            (super::Repr::Atom(actual, i), Sort::Atom { name, size }) => actual == name && i < size,
            (super::Repr::DenseMap(map), Sort::Map(keys, item)) => {
                map.domain.sort == **keys && map.packed_item.as_deref() == Some(item)
            }
            #[cfg(test)]
            (super::Repr::DenseSet(set), Sort::Set(item)) => set.domain.sort == **item,
            (super::Repr::Set(set), Sort::Set(_)) => set.is_empty(),
            (super::Repr::Map(map), Sort::Map(keys, _)) => map.is_empty() && keys.width() == Ok(0),
            (super::Repr::Record(values), Sort::Record(sorts)) => {
                values.len() == sorts.len()
                    && values.iter().zip(sorts).all(|(v, t)| v.packed_for(t))
            }
            (super::Repr::Seq(values), Sort::Seq(item, max)) => {
                values.len() <= *max && values.iter().all(|v| v.packed_for(item))
            }
            _ => false,
        }
    }
    pub(crate) fn has_dense_storage(&self) -> bool {
        match &self.0 {
            super::Repr::DenseMap(_) => true,
            #[cfg(test)]
            super::Repr::DenseSet(_) => true,
            super::Repr::Map(entries) => entries
                .iter()
                .any(|(k, v)| k.has_dense_storage() || v.has_dense_storage()),
            super::Repr::Set(entries) => entries.iter().any(Self::has_dense_storage),
            super::Repr::Record(values) | super::Repr::Seq(values) => {
                values.iter().any(Self::has_dense_storage)
            }
            _ => false,
        }
    }
    pub fn from_kind(kind: ValueKind) -> Self {
        match kind {
            ValueKind::Bool(v) => Self::Bool(v),
            ValueKind::Atom(n, i) => Self::Atom(n, i),
            ValueKind::Record(v) => Self::Record(v),
            ValueKind::Map(v) => Self::from_map(v),
            ValueKind::Set(v) => Self::from_set(v),
            ValueKind::Seq(v) => Self::Seq(v),
            ValueKind::Nat(v) => Self::Nat(v),
        }
    }
    #[cfg(test)]
    pub(crate) fn is_dense(&self) -> bool {
        matches!(self.0, super::Repr::DenseMap(_) | super::Repr::DenseSet(_))
    }
}
