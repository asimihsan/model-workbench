//! Bounded physical layout construction, independent of modeled work.
use super::FiniteKeys;
use crate::{Meter, Sort, Value};
use std::sync::Arc;

pub(crate) const MAX_UNIVERSE: usize = 4096;
pub(crate) const MAX_LAYOUT_NODES: usize = 16384;
pub(crate) const MAX_LAYOUT_WORK: u64 = 65536;

/// Representation promotion is separate from layout eligibility and semantics.
/// Candidate sets and small maps remain exercised explicitly; production only
/// promotes map layouts with at least three keys.
#[derive(Clone, Copy)]
pub(crate) struct StoragePolicy {
    minimum_universe: u8,
    dense_sets: bool,
    promote_constants: bool,
    temporal_storage: bool,
    compact_relations: bool,
}
impl StoragePolicy {
    pub const fn production() -> Self {
        Self {
            minimum_universe: 3,
            dense_sets: false,
            promote_constants: false,
            temporal_storage: false,
            compact_relations: false,
        }
    }
    pub const fn dense_sets(self) -> bool {
        self.dense_sets
    }
    pub const fn promote_constants(self) -> bool {
        self.promote_constants
    }
    pub const fn temporal_storage(self) -> bool {
        self.temporal_storage
    }
    pub const fn compact_relations(self) -> bool {
        self.compact_relations
    }
    #[cfg(test)]
    const fn candidate() -> Self {
        Self {
            minimum_universe: 0,
            dense_sets: true,
            promote_constants: true,
            temporal_storage: true,
            compact_relations: true,
        }
    }
}

#[derive(Debug)]
pub(crate) struct KeyDomain {
    pub sort: Sort,
    pub keys: FiniteKeys<Value>,
}

impl KeyDomain {
    pub fn index(&self, key: &Value) -> Option<usize> {
        use crate::ValueRef;
        match (&self.sort, key.kind()) {
            (Sort::Bool, ValueRef::Bool(value)) => Some(usize::from(value)),
            (Sort::Atom { name, size }, ValueRef::Atom(actual, ordinal)) => {
                (name == actual && ordinal < *size).then_some(ordinal)
            }
            _ => self.keys.index(key),
        }
    }
}

pub(crate) struct LayoutRegistry {
    policy: StoragePolicy,
    work: Meter,
    retained: usize,
    entries: Vec<(Sort, Option<Arc<KeyDomain>>)>,
}

impl LayoutRegistry {
    pub fn new() -> Self {
        Self::with_policy(StoragePolicy::production())
    }
    #[cfg(test)]
    pub fn candidate() -> Self {
        Self::with_policy(StoragePolicy::candidate())
    }
    pub fn policy(&self) -> StoragePolicy {
        self.policy
    }
    pub fn dense_sets_enabled(&self) -> bool {
        self.policy.dense_sets()
    }
    fn with_policy(policy: StoragePolicy) -> Self {
        Self {
            policy,
            work: Meter::new(Some(MAX_LAYOUT_WORK)),
            retained: 0,
            entries: Vec::new(),
        }
    }

    pub fn domain(&mut self, sort: &Sort) -> Option<Arc<KeyDomain>> {
        if let Some((_, result)) = self.entries.iter().find(|(key, _)| key == sort) {
            return result.clone();
        }
        if self.entries.len() >= MAX_UNIVERSE || self.work.charge().is_err() {
            return None;
        }
        let _phase = crate::observe::span(crate::observe::Phase::Layout);
        let built = self.build(sort);
        // Entry metadata is bounded as well as the retained key table.
        if self.entries.len() < MAX_UNIVERSE {
            self.entries.push((sort.clone(), built.clone()));
        }
        built
    }

    fn build(&mut self, sort: &Sort) -> Option<Arc<KeyDomain>> {
        let width = sort.width().ok()?;
        if width < usize::from(self.policy.minimum_universe) || width > MAX_UNIVERSE {
            return None;
        }
        let mut keys = Vec::new();
        let mut nodes = 0;
        for ordinal in 0..width {
            let key = sort.decode_generic(ordinal, Some(&self.work)).ok()?;
            let mut count = 0;
            key.account_nodes(&mut count, None).ok()?;
            nodes = usize::checked_add(nodes, count)?;
            if self.retained.checked_add(nodes)? > MAX_LAYOUT_NODES {
                return None;
            }
            keys.push(key);
        }
        keys.sort();
        let keys = FiniteKeys::new(keys)?;
        self.retained += nodes;
        Some(Arc::new(KeyDomain {
            sort: sort.clone(),
            keys,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn atom(name: &str, size: usize) -> Sort {
        Sort::Atom {
            name: name.into(),
            size,
        }
    }
    #[test]
    fn failed_layouts_are_memoized_without_retaining_partial_keys() {
        let mut registry = LayoutRegistry::new();
        let huge = atom("Huge", MAX_UNIVERSE + 1);
        assert!(registry.domain(&huge).is_none());
        let spent = registry.work.work();
        assert!(registry.domain(&huge).is_none());
        assert_eq!(registry.work.work(), spent);
        assert_eq!(registry.retained, 0);
        for i in 0..4 {
            assert!(registry.domain(&atom(&format!("K{i}"), 4096)).is_some());
        }
        assert_eq!(registry.retained, MAX_LAYOUT_NODES);
        let small = atom("Overflow", 3);
        assert!(registry.domain(&small).is_none());
        assert_eq!(registry.retained, MAX_LAYOUT_NODES);
        let spent = registry.work.work();
        assert!(registry.domain(&small).is_none());
        assert_eq!(registry.work.work(), spent);
    }
    #[test]
    fn work_exhaustion_falls_back_transactionally_and_remains_bounded() {
        let mut registry = LayoutRegistry {
            policy: StoragePolicy::production(),
            work: Meter::new(Some(4)),
            retained: 0,
            entries: Vec::new(),
        };
        assert!(registry.domain(&atom("K", 8)).is_none());
        assert_eq!(registry.retained, 0);
        assert_eq!(registry.work.work(), 4);
        assert!(registry.domain(&Sort::Bool).is_none());
        assert_eq!(registry.work.work(), 4);
    }
    #[test]
    fn direct_indices_check_nominal_sort_and_range() {
        let mut registry = LayoutRegistry::new();
        let keys = registry.domain(&atom("A", 4)).unwrap();
        assert_eq!(keys.index(&Value::Atom("A".into(), 3)), Some(3));
        assert_eq!(keys.index(&Value::Atom("A".into(), 4)), None);
        assert_eq!(keys.index(&Value::Atom("Other".into(), 3)), None);
        assert_eq!(keys.index(&Value::Nat(3)), None);
    }

    #[test]
    fn production_small_universes_fall_back_before_decoding_and_are_memoized() {
        for width in 0..=2 {
            let mut registry = LayoutRegistry::new();
            let sort = atom("Small", width);
            assert!(registry.domain(&sort).is_none());
            assert_eq!(
                registry.work.work(),
                1,
                "Only the layout attempt is charged"
            );
            assert_eq!(registry.retained, 0);
            assert!(registry.domain(&sort).is_none());
            assert_eq!(registry.work.work(), 1);
            assert!(LayoutRegistry::candidate().domain(&sort).is_some());
        }
        assert!(LayoutRegistry::new().domain(&atom("Three", 3)).is_some());
    }
}

#[cfg(test)]
mod generated {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn bounded_attempts_never_publish_partial_tables(width in 0usize..128,budget in 0u64..256) {
            let mut registry=LayoutRegistry{policy:StoragePolicy::production(),work:Meter::new(Some(budget)),retained:0,entries:Vec::new()};
            let sort=Sort::Atom{name:"K".into(),size:width};let domain=registry.domain(&sort);
            prop_assert!(registry.work.work()<=budget);
            match domain {Some(domain)=>{prop_assert_eq!(domain.keys.as_slice().len(),width);prop_assert_eq!(registry.retained,width);},None=>prop_assert_eq!(registry.retained,0)}
            let spent=registry.work.work();let retained=registry.retained;let _=registry.domain(&sort);prop_assert_eq!(registry.work.work(),spent);prop_assert_eq!(registry.retained,retained);
        }
    }
}
