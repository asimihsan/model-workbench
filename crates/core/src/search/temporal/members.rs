//! Sorted SCC membership, retaining the tree reference representation.
use crate::StorageMode;
use std::collections::BTreeSet;
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Members {
    Generic(BTreeSet<usize>),
    #[cfg(test)]
    Sorted(Vec<usize>),
}
impl Members {
    pub fn new(values: impl IntoIterator<Item = usize>, mode: StorageMode) -> Self {
        match mode {
            StorageMode::Generic => Self::Generic(values.into_iter().collect()),
            #[cfg(not(test))]
            StorageMode::Auto => Self::Generic(values.into_iter().collect()),
            #[cfg(test)]
            StorageMode::Auto => {
                let mut values: Vec<_> = values.into_iter().collect();
                values.sort_unstable();
                values.dedup();
                Self::Sorted(values)
            }
        }
    }
    #[cfg(not(test))]
    pub fn iter(&self) -> impl Iterator<Item = &usize> {
        let Self::Generic(tree) = self;
        tree.iter()
    }
    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = &usize> {
        let (tree, sorted) = match self {
            Self::Generic(tree) => (Some(tree), None),
            #[cfg(test)]
            Self::Sorted(ids) => (None, Some(ids)),
        };
        tree.into_iter()
            .flatten()
            .chain(sorted.into_iter().flatten())
    }
    pub fn storage_mode(&self) -> StorageMode {
        match self {
            Self::Generic(_) => StorageMode::Generic,
            #[cfg(test)]
            Self::Sorted(_) => StorageMode::Auto,
        }
    }
    pub fn contains(&self, id: &usize) -> bool {
        match self {
            Self::Generic(tree) => tree.contains(id),
            #[cfg(test)]
            Self::Sorted(ids) => ids.binary_search(id).is_ok(),
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Self::Generic(tree) => tree.len(),
            #[cfg(test)]
            Self::Sorted(ids) => ids.len(),
        }
    }
    pub fn first(&self) -> Option<&usize> {
        self.iter().next()
    }
}
impl PartialEq<BTreeSet<usize>> for Members {
    fn eq(&self, other: &BTreeSet<usize>) -> bool {
        self.iter().eq(other.iter())
    }
}
