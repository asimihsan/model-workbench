//! Ordered graph rows; contiguous candidates exist only in explicit tests.
#[cfg(test)]
use crate::DomainError;
use crate::{Diagnostic, Meter, StorageMode};

#[derive(Debug)]
pub(super) enum Rows<T> {
    Generic(Vec<Vec<T>>),
    #[cfg(test)]
    Packed {
        offsets: Vec<usize>,
        entries: Vec<T>,
    },
}
impl<T> From<Vec<Vec<T>>> for Rows<T> {
    fn from(rows: Vec<Vec<T>>) -> Self {
        Self::Generic(rows)
    }
}
impl<T> Rows<T> {
    pub fn new(mode: StorageMode) -> Self {
        match mode {
            StorageMode::Generic => Self::Generic(Vec::new()),
            #[cfg(not(test))]
            StorageMode::Auto => Self::Generic(Vec::new()),
            #[cfg(test)]
            StorageMode::Auto => Self::Packed {
                offsets: vec![0],
                entries: Vec::new(),
            },
        }
    }
    pub fn push(&mut self, row: Vec<T>) {
        match self {
            Self::Generic(rows) => rows.push(row),
            #[cfg(test)]
            Self::Packed { offsets, entries } => {
                let mut row = row;
                entries.append(&mut row);
                offsets.push(entries.len());
            }
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Self::Generic(rows) => rows.len(),
            #[cfg(test)]
            Self::Packed { offsets, .. } => offsets.len() - 1,
        }
    }
    #[cfg(not(test))]
    pub fn iter(&self) -> impl Iterator<Item = &[T]> {
        let Self::Generic(rows) = self;
        rows.iter().map(Vec::as_slice)
    }
    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = &[T]> {
        (0..self.len()).map(|index| &self[index])
    }
}
impl<T> std::ops::Index<usize> for Rows<T> {
    type Output = [T];
    fn index(&self, index: usize) -> &[T] {
        match self {
            Self::Generic(rows) => &rows[index],
            #[cfg(test)]
            Self::Packed { offsets, entries } => &entries[offsets[index]..offsets[index + 1]],
        }
    }
}

impl Rows<(usize, usize)> {
    #[cfg(not(test))]
    pub fn incoming(
        outgoing: &Rows<super::graph::Link>,
        _counts: Vec<usize>,
        meter: &Meter,
        _mode: StorageMode,
    ) -> Result<Self, Diagnostic> {
        let mut result = vec![Vec::new(); outgoing.len()];
        for (source, edges) in outgoing.iter().enumerate() {
            for (ordinal, edge) in edges.iter().enumerate() {
                meter.charge()?;
                result[edge.target.index()].push((source, ordinal));
            }
        }
        Ok(Self::Generic(result))
    }
    #[cfg(test)]
    pub fn incoming(
        outgoing: &Rows<super::graph::Link>,
        counts: Vec<usize>,
        meter: &Meter,
        mode: StorageMode,
    ) -> Result<Self, Diagnostic> {
        if mode == StorageMode::Generic {
            let mut result = vec![Vec::new(); outgoing.len()];
            for (source, edges) in outgoing.iter().enumerate() {
                for (ordinal, edge) in edges.iter().enumerate() {
                    meter.charge()?;
                    result[edge.target.index()].push((source, ordinal));
                }
            }
            return Ok(Self::Generic(result));
        }
        let mut offsets = Vec::with_capacity(counts.len() + 1);
        offsets.push(0usize);
        for count in counts {
            offsets.push(
                offsets
                    .last()
                    .unwrap()
                    .checked_add(count)
                    .ok_or(DomainError::CardinalityOverflow)?,
            );
        }
        let mut next = offsets[..offsets.len() - 1].to_vec();
        // Private initialized staging is never exposed before every slot is filled.
        let mut entries = vec![(0, 0); *offsets.last().unwrap()];
        for (source, edges) in outgoing.iter().enumerate() {
            for (ordinal, edge) in edges.iter().enumerate() {
                meter.charge()?;
                let cursor = &mut next[edge.target.index()];
                debug_assert!(crate::storage::cursor::cursor_has_room!(
                    *cursor,
                    offsets[edge.target.index() + 1]
                ));
                entries[*cursor] = (source, ordinal);
                *cursor += 1;
            }
        }
        debug_assert!(
            next.iter()
                .zip(&offsets[1..])
                .all(|(actual, end)| actual == end)
        );
        Ok(Self::Packed { offsets, entries })
    }
}
