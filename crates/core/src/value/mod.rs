mod accounting;
mod builder;
mod packing;
pub(crate) use builder::MapBuilder;
mod map;
mod set;
use map::{DenseMap, MapStorage};
pub use map::{MapRef, MapValue};
#[cfg(test)]
use set::DenseSet;
use set::SetStorage;
pub use set::{SetRef, SetValue};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    hash::{Hash, Hasher},
    sync::Arc,
};

/// An opaque logical modeled value. Storage is not part of value identity.
#[derive(Clone)]
pub struct Value(Repr);

#[derive(Clone, Debug)]
enum Repr {
    Bool(bool),
    Atom(Arc<str>, usize),
    Record(Vec<Value>),
    Set(BTreeSet<Value>),
    Map(BTreeMap<Value, Value>),
    Seq(Vec<Value>),
    Nat(usize),
    DenseMap(Box<DenseMap>),
    #[cfg(test)]
    DenseSet(Box<DenseSet>),
}

/// Owned logical view, independent of physical storage.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValueKind {
    Bool(bool),
    Atom(Arc<str>, usize),
    Record(Vec<Value>),
    Set(SetValue),
    Map(MapValue),
    Seq(Vec<Value>),
    Nat(usize),
}

/// Borrowed logical view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValueRef<'a> {
    Bool(bool),
    Atom(&'a Arc<str>, usize),
    Record(&'a Vec<Value>),
    Set(SetRef<'a>),
    Map(MapRef<'a>),
    Seq(&'a Vec<Value>),
    Nat(usize),
}

#[allow(non_snake_case)]
impl Value {
    /// Scalars have no alternative storage representation, even for a mismatched sort.
    #[inline]
    pub(crate) fn is_scalar(&self) -> bool {
        matches!(&self.0, Repr::Bool(_) | Repr::Atom(..) | Repr::Nat(_))
    }

    /// Copy scalar payloads directly without entering collection clone paths.
    #[inline(always)]
    pub(crate) fn cloned_scalar(&self) -> Option<Self> {
        match &self.0 {
            Repr::Bool(value) => Some(Self::Bool(*value)),
            Repr::Atom(name, index) => Some(Self::Atom(Arc::clone(name), *index)),
            Repr::Nat(value) => Some(Self::Nat(*value)),
            _ => None,
        }
    }

    #[inline]
    pub fn Bool(value: bool) -> Self {
        Self(Repr::Bool(value))
    }
    #[inline]
    pub fn Atom(name: Arc<str>, index: usize) -> Self {
        Self(Repr::Atom(name, index))
    }
    #[inline]
    pub fn Record(value: Vec<Value>) -> Self {
        Self(Repr::Record(value))
    }
    #[inline]
    pub fn Set(value: BTreeSet<Value>) -> Self {
        Self(Repr::Set(value))
    }
    #[inline]
    pub fn Map(value: BTreeMap<Value, Value>) -> Self {
        Self(Repr::Map(value))
    }
    #[inline]
    pub fn Seq(value: Vec<Value>) -> Self {
        Self(Repr::Seq(value))
    }
    #[inline]
    pub fn Nat(value: usize) -> Self {
        Self(Repr::Nat(value))
    }
    #[inline]
    pub fn from_map(value: MapValue) -> Self {
        Self(match value.0 {
            MapStorage::Generic(v) => Repr::Map(v),
            MapStorage::Dense(v) => Repr::DenseMap(v),
        })
    }
    #[inline]
    pub fn from_set(value: SetValue) -> Self {
        Self(match value.0 {
            SetStorage::Generic(v) => Repr::Set(v),
            #[cfg(test)]
            SetStorage::Dense(v) => Repr::DenseSet(v),
        })
    }
    #[inline(always)]
    pub fn kind(&self) -> ValueRef<'_> {
        match &self.0 {
            Repr::Bool(v) => ValueRef::Bool(*v),
            Repr::Atom(n, i) => ValueRef::Atom(n, *i),
            Repr::Record(v) => ValueRef::Record(v),
            Repr::Set(v) => ValueRef::Set(SetValue::borrow_tree(v)),
            #[cfg(test)]
            Repr::DenseSet(v) => ValueRef::Set(SetValue::borrow_dense(v)),
            Repr::Map(v) => ValueRef::Map(MapValue::borrow_tree(v)),
            Repr::DenseMap(v) => ValueRef::Map(MapValue::borrow_dense(v)),
            Repr::Seq(v) => ValueRef::Seq(v),
            Repr::Nat(v) => ValueRef::Nat(*v),
        }
    }
    #[inline(always)]
    pub fn into_kind(self) -> ValueKind {
        match self.0 {
            Repr::Bool(v) => ValueKind::Bool(v),
            Repr::Atom(n, i) => ValueKind::Atom(n, i),
            Repr::Record(v) => ValueKind::Record(v),
            Repr::Set(v) => ValueKind::Set(v.into()),
            #[cfg(test)]
            Repr::DenseSet(v) => ValueKind::Set(SetValue(SetStorage::Dense(v))),
            Repr::Map(v) => ValueKind::Map(v.into()),
            Repr::DenseMap(v) => ValueKind::Map(MapValue(MapStorage::Dense(v))),
            Repr::Seq(v) => ValueKind::Seq(v),
            Repr::Nat(v) => ValueKind::Nat(v),
        }
    }
}
impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.kind().fmt(f)
    }
}
impl Value {
    #[inline]
    fn rank(&self) -> u8 {
        match &self.0 {
            Repr::Bool(_) => 0,
            Repr::Atom(..) => 1,
            Repr::Record(_) => 2,
            Repr::Set(_) => 3,
            #[cfg(test)]
            Repr::DenseSet(_) => 3,
            Repr::Map(_) | Repr::DenseMap(_) => 4,
            Repr::Seq(_) => 5,
            Repr::Nat(_) => 6,
        }
    }
}
impl PartialEq for Value {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Repr::Bool(a), Repr::Bool(b)) => a == b,
            (Repr::Atom(an, ai), Repr::Atom(bn, bi)) => an == bn && ai == bi,
            (Repr::Record(a), Repr::Record(b)) | (Repr::Seq(a), Repr::Seq(b)) => a == b,
            (Repr::Nat(a), Repr::Nat(b)) => a == b,
            (Repr::Map(a), Repr::Map(b)) => a == b,
            (Repr::Set(a), Repr::Set(b)) => a == b,
            (Repr::DenseMap(a), Repr::DenseMap(b)) if Arc::ptr_eq(&a.domain, &b.domain) => {
                a.values == b.values
            }
            #[cfg(test)]
            (Repr::DenseSet(a), Repr::DenseSet(b)) if Arc::ptr_eq(&a.domain, &b.domain) => {
                a.words == b.words
            }
            _ => self.rank() == other.rank() && self.kind() == other.kind(),
        }
    }
}
impl Eq for Value {}
impl PartialOrd for Value {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Value {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Repr::Bool(a), Repr::Bool(b)) => a.cmp(b),
            (Repr::Atom(an, ai), Repr::Atom(bn, bi)) => an.cmp(bn).then_with(|| ai.cmp(bi)),
            (Repr::Record(a), Repr::Record(b)) | (Repr::Seq(a), Repr::Seq(b)) => a.cmp(b),
            (Repr::Nat(a), Repr::Nat(b)) => a.cmp(b),
            (Repr::Map(a), Repr::Map(b)) => a.cmp(b),
            (Repr::Set(a), Repr::Set(b)) => a.cmp(b),
            (Repr::DenseMap(a), Repr::DenseMap(b)) if Arc::ptr_eq(&a.domain, &b.domain) => {
                a.values.cmp(&b.values)
            }
            _ => {
                let rank = self.rank().cmp(&other.rank());
                if rank == Ordering::Equal {
                    self.kind().cmp(&other.kind())
                } else {
                    rank
                }
            }
        }
    }
}
impl Hash for Value {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Hash the logical discriminant, including for dense physical variants.
        // The payloads below use precisely the original derived hash protocol.
        std::mem::discriminant(&self.kind()).hash(state);
        match &self.0 {
            Repr::Bool(v) => v.hash(state),
            Repr::Atom(name, i) => {
                name.hash(state);
                i.hash(state);
            }
            Repr::Record(v) | Repr::Seq(v) => v.hash(state),
            Repr::Set(v) => v.hash(state),
            Repr::Map(v) => v.hash(state),
            Repr::Nat(v) => v.hash(state),
            Repr::DenseMap(v) => {
                v.values.len().hash(state);
                for (key, value) in v.domain.keys.as_slice().iter().zip(v.values.iter()) {
                    key.hash(state);
                    value.hash(state);
                }
            }
            #[cfg(test)]
            Repr::DenseSet(v) => SetValue::borrow_dense(v).hash(state),
        }
    }
}
impl From<BTreeMap<Value, Value>> for Value {
    fn from(v: BTreeMap<Value, Value>) -> Self {
        Self::Map(v)
    }
}
impl From<BTreeSet<Value>> for Value {
    fn from(v: BTreeSet<Value>) -> Self {
        Self::Set(v)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod foundation_tests {
    use super::*;
    #[test]
    fn logical_views_preserve_order_hash_size_and_thread_traits() {
        fn thread_safe<T: Send + Sync>() {}
        thread_safe::<Value>();
        assert_eq!(
            std::mem::size_of::<Value>(),
            4 * std::mem::size_of::<usize>()
        );
        let values = [
            Value::Bool(false),
            Value::Bool(true),
            Value::Atom("A".into(), 0),
            Value::Record(vec![]),
            Value::Set(BTreeSet::new()),
            Value::Map(BTreeMap::new()),
            Value::Seq(vec![]),
            Value::Nat(0),
        ];
        for (i, a) in values.iter().enumerate() {
            for (j, b) in values.iter().enumerate() {
                assert_eq!(a.cmp(b), i.cmp(&j));
            }
            let mut actual = std::collections::hash_map::DefaultHasher::new();
            let mut expected = std::collections::hash_map::DefaultHasher::new();
            a.hash(&mut actual);
            a.clone().into_kind().hash(&mut expected);
            assert_eq!(actual.finish(), expected.finish());
        }
        assert_eq!(Value::from(BTreeMap::new()), Value::Map(BTreeMap::new()));
        assert_eq!(Value::from(BTreeSet::new()), Value::Set(BTreeSet::new()));
    }
}
