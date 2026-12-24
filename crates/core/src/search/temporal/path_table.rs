//! Parent tables with a reference tree backend and reusable dense slots.
use crate::StorageMode;
#[cfg(test)]
use crate::storage::TouchedSlots;
use std::collections::BTreeMap;

pub(super) enum PathTable<T> {
    Generic(BTreeMap<usize, T>),
    #[cfg(test)]
    Dense(TouchedSlots<T>),
}
impl<T> PathTable<T> {
    pub fn new(_size: usize, mode: StorageMode) -> Self {
        match mode {
            StorageMode::Generic => Self::Generic(BTreeMap::new()),
            #[cfg(not(test))]
            StorageMode::Auto => Self::Generic(BTreeMap::new()),
            #[cfg(test)]
            StorageMode::Auto => Self::Dense(TouchedSlots::new(_size)),
        }
    }
    pub fn insert(&mut self, index: usize, value: T) -> bool {
        match self {
            Self::Generic(values) => match values.entry(index) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(value);
                    true
                }
                std::collections::btree_map::Entry::Occupied(_) => false,
            },
            #[cfg(test)]
            Self::Dense(values) => values.insert(index, value),
        }
    }
}
impl<T> std::ops::Index<&usize> for PathTable<T> {
    type Output = T;
    fn index(&self, index: &usize) -> &T {
        match self {
            Self::Generic(values) => &values[index],
            #[cfg(test)]
            Self::Dense(values) => values.get(*index).expect("validated witness path parent"),
        }
    }
}
