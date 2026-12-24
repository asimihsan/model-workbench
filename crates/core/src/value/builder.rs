//! Transactional map assembly. Incomplete/foreign-key maps retain generic behavior.
use super::{
    MapValue, Value,
    map::{DenseMap, MapStorage},
};
use crate::storage::KeyDomain;
use std::{collections::BTreeMap, sync::Arc};
pub(crate) struct MapBuilder {
    domain: Option<Arc<KeyDomain>>,
    slots: Vec<Option<Value>>,
    generic: BTreeMap<Value, Value>,
}
impl MapBuilder {
    pub fn new(domain: Option<Arc<KeyDomain>>) -> Self {
        let slots = domain
            .as_ref()
            .map_or_else(Vec::new, |d| vec![None; d.keys.as_slice().len()]);
        Self {
            domain,
            slots,
            generic: BTreeMap::new(),
        }
    }
    pub fn insert(&mut self, key: Value, value: Value) -> Option<Value> {
        if let Some(domain) = &self.domain {
            if let Some(i) = domain.index(&key) {
                return self.slots[i].replace(value);
            }
            let domain = self.domain.take().expect("domain checked");
            for (key, value) in domain
                .keys
                .as_slice()
                .iter()
                .cloned()
                .zip(self.slots.drain(..))
            {
                if let Some(value) = value {
                    self.generic.insert(key, value);
                }
            }
        }
        self.generic.insert(key, value)
    }
    pub fn finish(self) -> MapValue {
        if let Some(domain) = self.domain {
            if !self.slots.is_empty() && self.slots.iter().all(Option::is_some) {
                return MapValue(MapStorage::Dense(Box::new(DenseMap {
                    domain,
                    packed_item: None,
                    values: self.slots.into_iter().flatten().collect(),
                })));
            }
            return MapValue::from(
                domain
                    .keys
                    .as_slice()
                    .iter()
                    .cloned()
                    .zip(self.slots)
                    .filter_map(|(k, v)| v.map(|v| (k, v)))
                    .collect::<BTreeMap<_, _>>(),
            );
        }
        MapValue::from(self.generic)
    }
}
