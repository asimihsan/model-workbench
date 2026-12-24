use super::Value;
#[cfg(test)]
use crate::storage::KeyDomain;
use std::collections::BTreeSet;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct DenseSet {
    pub domain: Arc<KeyDomain>,
    pub words: Box<[u64]>,
    pub len: usize,
}
#[derive(Clone)]
pub(super) enum SetStorage {
    Generic(BTreeSet<Value>),
    #[cfg(test)]
    Dense(Box<DenseSet>),
}
#[derive(Clone)]
/// Owned logical set. Production uses tree storage; private tests retain the
/// dense candidate and its foreign-key fallback without new validation errors.
pub struct SetValue(pub(super) SetStorage);
#[derive(Clone, Copy)]
enum SetBorrow<'a> {
    Generic(&'a BTreeSet<Value>),
    #[cfg(test)]
    Dense(&'a DenseSet),
}
#[derive(Clone, Copy)]
/// Borrowed logical set; canonical iteration hides its physical backend.
pub struct SetRef<'a>(SetBorrow<'a>);
enum SetIterInner<'a> {
    Generic(std::collections::btree_set::Iter<'a, Value>),
    #[cfg(test)]
    Dense {
        set: &'a DenseSet,
        index: usize,
    },
}
/// Canonically ordered borrowed set iterator.
pub struct SetIter<'a>(SetIterInner<'a>);
impl<'a> Iterator for SetIter<'a> {
    type Item = &'a Value;
    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.0 {
            SetIterInner::Generic(iter) => iter.size_hint(),
            #[cfg(test)]
            SetIterInner::Dense { .. } => (0, None),
        }
    }
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            SetIterInner::Generic(i) => i.next(),
            #[cfg(test)]
            SetIterInner::Dense { set, index } => {
                while *index < set.domain.keys.as_slice().len() {
                    let i = *index;
                    *index += 1;
                    if set.words[i / 64] & (1 << (i % 64)) != 0 {
                        return Some(&set.domain.keys.as_slice()[i]);
                    }
                }
                None
            }
        }
    }
}
enum SetIntoIterInner {
    Generic(std::collections::btree_set::IntoIter<Value>),
    #[cfg(test)]
    Dense {
        set: Box<DenseSet>,
        index: usize,
    },
}
/// Canonically ordered owning set iterator.
pub struct SetIntoIter(SetIntoIterInner);

// Unqualified storage cannot add tags or iterator state to production sets.
// These compile in ordinary native/WASM builds, unlike candidate unit tests.
#[cfg(not(test))]
const _: () = {
    assert!(std::mem::size_of::<SetValue>() == std::mem::size_of::<BTreeSet<Value>>());
    assert!(std::mem::size_of::<SetRef<'_>>() == std::mem::size_of::<&BTreeSet<Value>>());
    assert!(
        std::mem::size_of::<SetIter<'_>>()
            == std::mem::size_of::<std::collections::btree_set::Iter<'_, Value>>()
    );
    assert!(
        std::mem::size_of::<SetIntoIter>()
            == std::mem::size_of::<std::collections::btree_set::IntoIter<Value>>()
    );
};
impl Iterator for SetIntoIter {
    type Item = Value;
    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.0 {
            SetIntoIterInner::Generic(iter) => iter.size_hint(),
            #[cfg(test)]
            SetIntoIterInner::Dense { .. } => (0, None),
        }
    }
    #[inline]
    fn next(&mut self) -> Option<Value> {
        match &mut self.0 {
            SetIntoIterInner::Generic(i) => i.next(),
            #[cfg(test)]
            SetIntoIterInner::Dense { set, index } => {
                while *index < set.domain.keys.as_slice().len() {
                    let i = *index;
                    *index += 1;
                    if set.words[i / 64] & (1 << (i % 64)) != 0 {
                        return Some(set.domain.keys.as_slice()[i].clone());
                    }
                }
                None
            }
        }
    }
}
impl<'a> SetRef<'a> {
    #[inline]
    pub fn iter(&self) -> SetIter<'a> {
        match self.0 {
            SetBorrow::Generic(v) => SetIter::generic(v.iter()),
            #[cfg(test)]
            SetBorrow::Dense(set) => SetIter::dense(set),
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        match self.0 {
            SetBorrow::Generic(v) => v.len(),
            #[cfg(test)]
            SetBorrow::Dense(v) => v.len,
        }
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    #[inline]
    pub fn contains(&self, key: &Value) -> bool {
        match self.0 {
            SetBorrow::Generic(v) => v.contains(key),
            #[cfg(test)]
            SetBorrow::Dense(v) => v
                .domain
                .index(key)
                .is_some_and(|i| v.words[i / 64] & (1 << (i % 64)) != 0),
        }
    }
}
impl SetValue {
    /// Dispatch once before traversal, preserving canonical order and lazy exits.
    #[inline]
    pub(crate) fn try_visit<B, E>(
        self,
        visit: impl FnMut(Value) -> Result<std::ops::ControlFlow<B>, E>,
    ) -> Result<std::ops::ControlFlow<B>, E> {
        match self.0 {
            SetStorage::Generic(values) => visit_values(values, visit),
            #[cfg(test)]
            SetStorage::Dense(values) => visit_values(SetIntoIter::dense(values), visit),
        }
    }
    /// Recover the reference tree without rebuilding an existing Generic set.
    /// Dense values convert through their canonical logical iteration order.
    pub(crate) fn into_tree(self) -> BTreeSet<Value> {
        match self.0 {
            SetStorage::Generic(values) => values,
            #[cfg(test)]
            SetStorage::Dense(values) => Self(SetStorage::Dense(values)).into_iter().collect(),
        }
    }
    #[inline]
    pub fn as_ref(&self) -> SetRef<'_> {
        SetRef(match &self.0 {
            SetStorage::Generic(v) => SetBorrow::Generic(v),
            #[cfg(test)]
            SetStorage::Dense(v) => SetBorrow::Dense(v),
        })
    }
    #[inline]
    pub fn iter(&self) -> SetIter<'_> {
        self.as_ref().iter()
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.as_ref().len()
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    #[inline]
    pub fn contains(&self, k: &Value) -> bool {
        self.as_ref().contains(k)
    }
    #[inline]
    pub fn insert(&mut self, k: Value) -> bool {
        match &mut self.0 {
            SetStorage::Generic(v) => v.insert(k),
            #[cfg(test)]
            SetStorage::Dense(v) => {
                if let Some(i) = v.domain.index(&k) {
                    let bit = 1 << (i % 64);
                    let fresh = v.words[i / 64] & bit == 0;
                    if fresh {
                        v.words[i / 64] |= bit;
                        v.len += 1;
                    }
                    return fresh;
                }
                let old = std::mem::replace(&mut self.0, SetStorage::Generic(BTreeSet::new()));
                let mut tree: BTreeSet<_> = SetValue(old).into_iter().collect();
                let fresh = tree.insert(k);
                self.0 = SetStorage::Generic(tree);
                fresh
            }
        }
    }
}
impl Default for SetValue {
    fn default() -> Self {
        Self(SetStorage::Generic(BTreeSet::new()))
    }
}
impl From<BTreeSet<Value>> for SetValue {
    fn from(v: BTreeSet<Value>) -> Self {
        Self(SetStorage::Generic(v))
    }
}
impl IntoIterator for SetValue {
    type Item = Value;
    type IntoIter = SetIntoIter;
    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        match self.0 {
            SetStorage::Generic(v) => SetIntoIter::generic(v.into_iter()),
            #[cfg(test)]
            SetStorage::Dense(set) => SetIntoIter::dense(set),
        }
    }
}
impl<'a> IntoIterator for SetRef<'a> {
    type Item = &'a Value;
    type IntoIter = SetIter<'a>;
    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl std::fmt::Debug for SetRef<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}
impl std::fmt::Debug for SetValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_ref().fmt(f)
    }
}
impl PartialEq for SetRef<'_> {
    #[inline]
    fn eq(&self, o: &Self) -> bool {
        self.len() == o.len() && self.iter().eq(o.iter())
    }
}
impl Eq for SetRef<'_> {}
impl PartialOrd for SetRef<'_> {
    #[inline]
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for SetRef<'_> {
    #[inline]
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.iter().cmp(o.iter())
    }
}
impl std::hash::Hash for SetRef<'_> {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, s: &mut H) {
        self.len().hash(s);
        for v in self.iter() {
            v.hash(s);
        }
    }
}
impl PartialEq for SetValue {
    #[inline]
    fn eq(&self, o: &Self) -> bool {
        self.as_ref() == o.as_ref()
    }
}
impl Eq for SetValue {}
impl PartialOrd for SetValue {
    #[inline]
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for SetValue {
    #[inline]
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.as_ref().cmp(&o.as_ref())
    }
}
impl std::hash::Hash for SetValue {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, s: &mut H) {
        std::hash::Hash::hash(&self.as_ref(), s)
    }
}
impl SetValue {
    pub(super) fn borrow_tree(v: &BTreeSet<Value>) -> SetRef<'_> {
        SetRef(SetBorrow::Generic(v))
    }
    #[cfg(test)]
    pub(super) fn borrow_dense(v: &DenseSet) -> SetRef<'_> {
        SetRef(SetBorrow::Dense(v))
    }
}

impl SetIntoIter {
    fn generic(v: std::collections::btree_set::IntoIter<Value>) -> Self {
        Self(SetIntoIterInner::Generic(v))
    }
}
#[cfg(test)]
impl SetIntoIter {
    #[cfg(test)]
    fn dense(v: Box<DenseSet>) -> Self {
        Self(SetIntoIterInner::Dense { set: v, index: 0 })
    }
}

impl<'a> SetIter<'a> {
    fn generic(v: std::collections::btree_set::Iter<'a, Value>) -> Self {
        Self(SetIterInner::Generic(v))
    }
    #[cfg(test)]
    fn dense(v: &'a DenseSet) -> Self {
        Self(SetIterInner::Dense { set: v, index: 0 })
    }
}

#[inline]
fn visit_values<B, E>(
    values: impl IntoIterator<Item = Value>,
    mut visit: impl FnMut(Value) -> Result<std::ops::ControlFlow<B>, E>,
) -> Result<std::ops::ControlFlow<B>, E> {
    for value in values {
        if let std::ops::ControlFlow::Break(result) = visit(value)? {
            return Ok(std::ops::ControlFlow::Break(result));
        }
    }
    Ok(std::ops::ControlFlow::Continue(()))
}

#[cfg(test)]
#[path = "set_visit_tests.rs"]
mod visit_tests;
