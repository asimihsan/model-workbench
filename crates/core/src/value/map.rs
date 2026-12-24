use super::Value;
use crate::storage::KeyDomain;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug)]
pub(crate) struct DenseMap {
    pub domain: Arc<KeyDomain>,
    pub values: Box<[Value]>,
    /// Present only after recursively packing every value for this item sort.
    pub packed_item: Option<Arc<crate::Sort>>,
}

#[derive(Clone)]
pub(super) enum MapStorage {
    #[doc(hidden)]
    Generic(BTreeMap<Value, Value>),
    #[doc(hidden)]
    Dense(Box<DenseMap>),
}
#[derive(Clone, Copy)]
enum MapBorrow<'a> {
    Generic(&'a BTreeMap<Value, Value>),
    Dense(&'a DenseMap),
}

#[derive(Clone)]
/// Owned logical total map. Updates preserve eligible dense storage.
/// Foreign keys fall back to tree storage without adding validation errors.
pub struct MapValue(pub(super) MapStorage);
#[derive(Clone, Copy)]
/// Borrowed logical total map; canonical iteration hides its physical backend.
pub struct MapRef<'a>(MapBorrow<'a>);

enum MapIterInner<'a> {
    Generic(std::collections::btree_map::Iter<'a, Value, Value>),
    Dense(std::iter::Zip<std::slice::Iter<'a, Value>, std::slice::Iter<'a, Value>>),
}
/// Canonically ordered borrowed total map iterator.
pub struct MapIter<'a>(MapIterInner<'a>);
impl<'a> Iterator for MapIter<'a> {
    type Item = (&'a Value, &'a Value);
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.0 {
            MapIterInner::Generic(iter) => iter.size_hint(),
            MapIterInner::Dense(iter) => iter.size_hint(),
        }
    }
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            MapIterInner::Generic(i) => i.next(),
            MapIterInner::Dense(i) => i.next(),
        }
    }
}
enum MapIntoIterInner {
    Generic(std::collections::btree_map::IntoIter<Value, Value>),
    Dense {
        domain: Arc<KeyDomain>,
        values: std::vec::IntoIter<Value>,
        index: usize,
    },
}
/// Canonically ordered owning total map iterator.
pub struct MapIntoIter(MapIntoIterInner);
impl Iterator for MapIntoIter {
    type Item = (Value, Value);
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.0 {
            MapIntoIterInner::Generic(iter) => iter.size_hint(),
            MapIntoIterInner::Dense { values, .. } => values.size_hint(),
        }
    }
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            MapIntoIterInner::Generic(i) => i.next(),
            MapIntoIterInner::Dense {
                domain,
                values,
                index,
            } => {
                let value = values.next()?;
                let key = domain.keys.as_slice()[*index].clone();
                *index += 1;
                Some((key, value))
            }
        }
    }
}
impl<'a> MapRef<'a> {
    #[inline]
    pub fn iter(&self) -> MapIter<'a> {
        match self.0 {
            MapBorrow::Generic(v) => MapIter::generic(v.iter()),
            MapBorrow::Dense(v) => {
                MapIter::dense(v.domain.keys.as_slice().iter().zip(v.values.iter()))
            }
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        match self.0 {
            MapBorrow::Generic(v) => v.len(),
            MapBorrow::Dense(v) => v.values.len(),
        }
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    #[inline]
    pub fn get(&self, key: &Value) -> Option<&Value> {
        match self.0 {
            MapBorrow::Generic(v) => v.get(key),
            MapBorrow::Dense(v) => v.domain.index(key).and_then(|i| v.values.get(i)),
        }
    }
    #[inline]
    pub fn keys(&self) -> impl Iterator<Item = &Value> {
        self.iter().map(|(k, _)| k)
    }
    #[inline]
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.iter().map(|(_, v)| v)
    }
}
impl MapValue {
    #[inline]
    pub fn as_ref(&self) -> MapRef<'_> {
        match &self.0 {
            MapStorage::Generic(v) => MapRef(MapBorrow::Generic(v)),
            MapStorage::Dense(v) => MapRef(MapBorrow::Dense(v)),
        }
    }
    #[inline]
    pub fn iter(&self) -> MapIter<'_> {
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
    pub fn get(&self, key: &Value) -> Option<&Value> {
        match &self.0 {
            MapStorage::Generic(v) => v.get(key),
            MapStorage::Dense(v) => v.domain.index(key).and_then(|i| v.values.get(i)),
        }
    }
    #[inline]
    pub fn keys(&self) -> impl Iterator<Item = &Value> {
        self.iter().map(|(k, _)| k)
    }
    #[inline]
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.iter().map(|(_, v)| v)
    }
    #[inline]
    pub fn insert(&mut self, key: Value, value: Value) -> Option<Value> {
        match &mut self.0 {
            MapStorage::Generic(v) => v.insert(key, value),
            MapStorage::Dense(v) => {
                if let Some(i) = v.domain.index(&key) {
                    if !v
                        .packed_item
                        .as_ref()
                        .is_some_and(|sort| value.packed_for(sort))
                    {
                        v.packed_item = None;
                    }
                    return Some(std::mem::replace(&mut v.values[i], value));
                }
                let previous = std::mem::replace(&mut self.0, MapStorage::Generic(BTreeMap::new()));
                let mut tree: BTreeMap<_, _> = MapValue(previous).into_iter().collect();
                let old = tree.insert(key, value);
                self.0 = MapStorage::Generic(tree);
                old
            }
        }
    }
}
impl IntoIterator for MapValue {
    type Item = (Value, Value);
    type IntoIter = MapIntoIter;
    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        match self.0 {
            MapStorage::Generic(v) => MapIntoIter::generic(v.into_iter()),
            MapStorage::Dense(v) => MapIntoIter(MapIntoIterInner::Dense {
                domain: v.domain,
                values: v.values.into_vec().into_iter(),
                index: 0,
            }),
        }
    }
}
impl<'a> IntoIterator for MapRef<'a> {
    type Item = (&'a Value, &'a Value);
    type IntoIter = MapIter<'a>;
    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl Default for MapValue {
    fn default() -> Self {
        Self(MapStorage::Generic(BTreeMap::new()))
    }
}
impl From<BTreeMap<Value, Value>> for MapValue {
    fn from(v: BTreeMap<Value, Value>) -> Self {
        Self(MapStorage::Generic(v))
    }
}
impl std::fmt::Debug for MapRef<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}
impl std::fmt::Debug for MapValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_ref().fmt(f)
    }
}
impl PartialEq for MapRef<'_> {
    #[inline]
    fn eq(&self, o: &Self) -> bool {
        self.len() == o.len() && self.iter().eq(o.iter())
    }
}
impl Eq for MapRef<'_> {}
impl PartialOrd for MapRef<'_> {
    #[inline]
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for MapRef<'_> {
    #[inline]
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.iter().cmp(o.iter())
    }
}
impl std::hash::Hash for MapRef<'_> {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, s: &mut H) {
        self.len().hash(s);
        for p in self.iter() {
            p.hash(s);
        }
    }
}
impl PartialEq for MapValue {
    #[inline]
    fn eq(&self, o: &Self) -> bool {
        self.as_ref() == o.as_ref()
    }
}
impl Eq for MapValue {}
impl PartialOrd for MapValue {
    #[inline]
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for MapValue {
    #[inline]
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.as_ref().cmp(&o.as_ref())
    }
}
impl std::hash::Hash for MapValue {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, s: &mut H) {
        std::hash::Hash::hash(&self.as_ref(), s)
    }
}
impl MapValue {
    pub(super) fn borrow_tree(v: &BTreeMap<Value, Value>) -> MapRef<'_> {
        MapRef(MapBorrow::Generic(v))
    }
    pub(super) fn borrow_dense(v: &DenseMap) -> MapRef<'_> {
        MapRef(MapBorrow::Dense(v))
    }
}

impl MapIntoIter {
    fn generic(v: std::collections::btree_map::IntoIter<Value, Value>) -> Self {
        Self(MapIntoIterInner::Generic(v))
    }
}

impl<'a> MapIter<'a> {
    fn generic(v: std::collections::btree_map::Iter<'a, Value, Value>) -> Self {
        Self(MapIterInner::Generic(v))
    }
    fn dense(v: std::iter::Zip<std::slice::Iter<'a, Value>, std::slice::Iter<'a, Value>>) -> Self {
        Self(MapIterInner::Dense(v))
    }
}
