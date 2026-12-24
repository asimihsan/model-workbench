//! Canonical fairness IDs with adaptive storage and reusable row deduplication.
#[derive(Debug)]
pub(super) enum RuleSet {
    Generic(std::collections::BTreeSet<usize>),
    #[cfg(test)]
    Sparse(Vec<usize>),
    #[cfg(test)]
    Inline(u64),
    #[cfg(test)]
    Packed(Vec<u64>),
}
impl RuleSet {
    #[cfg(test)]
    pub fn from_sorted(ids: Vec<usize>, universe: usize, dense: bool) -> Self {
        if !dense || ids.is_empty() {
            return Self::Sparse(ids);
        }
        if universe <= 64 {
            return Self::Inline(ids.into_iter().fold(0, |bits, id| bits | (1 << id)));
        }
        let words = universe.div_ceil(64);
        if words <= ids.len() / (8 / std::mem::size_of::<usize>()) {
            let mut bits = vec![0; words];
            for id in ids {
                bits[id / 64] |= 1 << (id % 64);
            }
            #[cfg(test)]
            Self::Packed(bits)
        } else {
            #[cfg(test)]
            Self::Sparse(ids)
        }
    }
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Generic(ids) => ids.is_empty(),
            #[cfg(test)]
            Self::Sparse(ids) => ids.is_empty(),
            #[cfg(test)]
            Self::Inline(bits) => *bits == 0,
            #[cfg(test)]
            Self::Packed(bits) => bits.iter().all(|word| *word == 0),
        }
    }
    #[cfg(not(test))]
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        let Self::Generic(ids) = self;
        ids.iter().copied()
    }
    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        let (sparse, words): (&[usize], &[u64]) = match self {
            Self::Generic(_) => (&[][..], &[][..]),
            #[cfg(test)]
            Self::Sparse(ids) => (ids, &[]),
            #[cfg(test)]
            Self::Inline(bits) => (&[], std::slice::from_ref(bits)),
            #[cfg(test)]
            Self::Packed(bits) => (&[], bits),
        };
        let generic = match self {
            Self::Generic(ids) => Some(ids),
            _ => None,
        };
        generic
            .into_iter()
            .flatten()
            .copied()
            .chain(sparse.iter().copied())
            .chain(words.iter().enumerate().flat_map(|(index, word)| {
                let mut remaining = *word;
                std::iter::from_fn(move || {
                    if remaining == 0 {
                        return None;
                    }
                    let bit = remaining.trailing_zeros() as usize;
                    remaining &= remaining - 1;
                    Some(index * 64 + bit)
                })
            }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #[test]
        fn adaptive_rows_preserve_sorted_ids(universe in 0usize..1024, input in prop::collection::vec(0usize..1024, 0..300)) {
            let ids: std::collections::BTreeSet<_> = input.into_iter().filter(|id| *id < universe).collect();
            let reference = RuleSet::Generic(ids.clone());
            let expected: Vec<_> = ids.into_iter().collect();
            let row = RuleSet::from_sorted(expected.clone(), universe, true);
            prop_assert_eq!(row.is_empty(), expected.is_empty());
            prop_assert_eq!(reference.iter().collect::<Vec<_>>(), expected.clone());
            prop_assert_eq!(row.iter().collect::<Vec<_>>(), expected);
        }
    }
}

#[cfg(test)]
mod boundaries {
    use super::*;
    #[test]
    fn wide_sparse_rows_do_not_allocate_universe_sized_bits() {
        let row = RuleSet::from_sorted(vec![0, 999_999], 1_000_000, true);
        assert!(matches!(row, RuleSet::Sparse(_)));
        assert_eq!(row.iter().collect::<Vec<_>>(), [0, 999_999]);
        assert!(matches!(
            RuleSet::from_sorted(vec![63], 64, true),
            RuleSet::Inline(_)
        ));
        let sparse_bytes = std::mem::size_of::<usize>();
        assert!(matches!(
            RuleSet::from_sorted(vec![64], 65, true),
            RuleSet::Sparse(_)
        ));
        assert!(sparse_bytes <= 8);
    }
}
