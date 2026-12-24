#[cfg(test)]
pub(crate) mod cursor;
mod layout;
pub(crate) use layout::{KeyDomain, LayoutRegistry, StoragePolicy};
// Physical storage primitives; logical values and accounting live elsewhere.
#[cfg(test)]
mod scratch;
#[cfg(test)]
pub(crate) use scratch::TouchedSlots;

/// Immutable canonical keys. Compound domains use binary search without a second index.
#[derive(Debug)]
pub(crate) struct FiniteKeys<K> {
    keys: Box<[K]>,
}

impl<K: Ord> FiniteKeys<K> {
    pub fn new(keys: Vec<K>) -> Option<Self> {
        if keys.windows(2).any(|pair| pair[0] >= pair[1]) {
            return None;
        }
        Some(Self {
            keys: keys.into_boxed_slice(),
        })
    }

    pub fn index(&self, key: &K) -> Option<usize> {
        self.keys.binary_search(key).ok()
    }

    pub fn as_slice(&self) -> &[K] {
        &self.keys
    }
}
