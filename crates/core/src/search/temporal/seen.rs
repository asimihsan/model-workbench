//! SCC traversal marks. Dense storage is borrowed across refinements, never per component.
#[cfg(test)]
use crate::storage::TouchedSlots;
use std::collections::HashSet;

#[cfg(test)]
pub(super) enum Seen<'a> {
    Generic(HashSet<usize>),
    Dense(&'a mut TouchedSlots<()>),
}
#[cfg(test)]
impl<'a> Seen<'a> {
    pub fn new(dense: Option<&'a mut TouchedSlots<()>>) -> Self {
        let mut result = match dense {
            Some(slots) => Self::Dense(slots),
            None => Self::Generic(HashSet::new()),
        };
        result.clear();
        result
    }
    pub fn insert(&mut self, id: usize) -> bool {
        match self {
            Self::Generic(values) => values.insert(id),
            Self::Dense(values) => values.insert(id, ()),
        }
    }
    pub fn clear(&mut self) {
        match self {
            Self::Generic(values) => values.clear(),
            Self::Dense(values) => values.clear(),
        }
    }
}

/// Production owns the original hash set, without a candidate enum/lifetime.
#[cfg(not(test))]
pub(super) struct Seen(HashSet<usize>);
#[cfg(not(test))]
impl Seen {
    pub fn new() -> Self {
        Self(HashSet::new())
    }
    pub fn insert(&mut self, id: usize) -> bool {
        self.0.insert(id)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}
