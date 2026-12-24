//! Execution-local physical storage and declared type metadata.
use super::{Context, Expr};

#[cfg(test)]
#[path = "candidate_runtime.rs"]
mod candidate;
#[cfg(test)]
pub(crate) use candidate::RuntimeTypes;

// Only candidate tests can activate runtime typing. Production carries no
// frame pointer, type cache, or per-expression candidate branch state.
#[cfg(test)]
pub(crate) type RuntimeFrame<'a> = Option<Box<RuntimeTypes<'a>>>;
#[cfg(not(test))]
pub(crate) type RuntimeFrame<'a> = std::marker::PhantomData<&'a ()>;

#[cfg(not(test))]
const _: () = assert!(std::mem::size_of::<RuntimeFrame<'_>>() == 0);

use crate::{
    Sort, StorageMode, Value,
    storage::{LayoutRegistry, StoragePolicy},
};
use std::{borrow::Cow, cell::RefCell, sync::Arc};

/// Separate from the semantic Meter: representation decisions cannot consume
/// modeled work, create query errors, or live in a shared checked model.
pub(crate) struct StorageContext {
    layouts: Option<RefCell<LayoutRegistry>>,
    #[cfg(test)]
    metadata: Option<candidate::TypeMetadata>,
    policy: StoragePolicy,
}
impl StorageContext {
    pub fn new(mode: StorageMode) -> Self {
        Self::with_layouts((mode == StorageMode::Auto).then(LayoutRegistry::new))
    }
    #[cfg(test)]
    pub(crate) fn candidate(mode: StorageMode) -> Self {
        Self::with_layouts((mode == StorageMode::Auto).then(LayoutRegistry::candidate))
    }
    fn with_layouts(layouts: Option<LayoutRegistry>) -> Self {
        // Runtime type inference is only needed by the private set candidate.
        // Production map builders and decoders already own their key sorts.
        #[cfg(test)]
        let metadata = layouts
            .as_ref()
            .filter(|layouts| layouts.dense_sets_enabled())
            .map(|_| candidate::TypeMetadata::new());
        let policy = layouts
            .as_ref()
            .map_or(StoragePolicy::production(), LayoutRegistry::policy);
        Self {
            layouts: layouts.map(RefCell::new),
            #[cfg(test)]
            metadata,
            policy,
        }
    }
    #[cfg(not(test))]
    #[inline(always)]
    pub fn runtime_types<'a>(
        &self,
        _constants: &'a [Sort],
        _current: &'a [Sort],
        _next: &'a [Sort],
    ) -> RuntimeFrame<'a> {
        RuntimeFrame::default()
    }
    pub fn is_generic(&self) -> bool {
        self.layouts.is_none()
    }
    #[inline]
    pub fn map_builder(&self, keys: &Sort) -> crate::value::MapBuilder {
        let domain = self
            .layouts
            .as_ref()
            .and_then(|layouts| layouts.borrow_mut().domain(keys));
        crate::value::MapBuilder::new(domain)
    }
    #[inline(always)]
    pub fn pack(&self, value: Value, sort: &Sort) -> Value {
        // Scalars have no alternative collection representation. Keep this
        // identity path ahead of registry borrowing and domain validation.
        if value.is_scalar() {
            return value;
        }
        self.pack_collection(value, sort)
    }
    fn pack_collection(&self, value: Value, sort: &Sort) -> Value {
        match &self.layouts {
            Some(layouts) => value.pack(sort, &mut layouts.borrow_mut()),
            None => value.into_generic(),
        }
    }
    pub fn compact_relations_enabled(&self) -> bool {
        !self.is_generic() && self.policy.compact_relations()
    }
    pub fn temporal_storage_mode(&self) -> StorageMode {
        crate::temporal_storage_mode(
            if self.is_generic() {
                StorageMode::Generic
            } else {
                StorageMode::Auto
            },
            self.policy.temporal_storage(),
        )
    }
    pub fn bind_constants<'a>(&self, constants: &'a [Value], sorts: &[Sort]) -> Cow<'a, [Value]> {
        if self.is_generic() {
            if constants.iter().any(Value::has_dense_storage) {
                Cow::Owned(constants.iter().cloned().map(Value::into_generic).collect())
            } else {
                Cow::Borrowed(constants)
            }
        } else if self.policy.promote_constants() {
            Cow::Owned(
                constants
                    .iter()
                    .cloned()
                    .zip(sorts)
                    .map(|(value, sort)| self.pack(value, sort))
                    .collect(),
            )
        } else {
            Cow::Borrowed(constants)
        }
    }
    #[inline(always)]
    pub fn constant_value(&self, value: Value, sort: &Sort) -> Value {
        // Production constant handling is identity, so keep it in the caller.
        if self.layouts.is_some() && !self.policy.promote_constants() {
            return value;
        }
        self.pack(value, sort)
    }
    #[inline(always)]
    pub fn decode_constant(
        &self,
        sort: &Sort,
        ordinal: usize,
        meter: Option<&crate::Meter>,
    ) -> Result<Value, super::Diagnostic> {
        if self.policy.promote_constants() && self.layouts.is_some() {
            sort.decode_with_storage(ordinal, meter, self)
        } else {
            sort.decode_generic(ordinal, meter)
        }
    }
}
impl<'a> Context<'a, Value> {
    #[inline]
    pub(super) fn decode(&self, sort: &Sort, ordinal: usize) -> Result<Value, super::Diagnostic> {
        match self.storage {
            Some(storage) => sort.decode_with_storage(ordinal, self.meter, storage),
            None => sort.decode_generic(ordinal, self.meter),
        }
    }
    #[inline]
    pub(super) fn map_builder(&self, keys: &Sort) -> crate::value::MapBuilder {
        self.storage.map_or_else(
            || crate::value::MapBuilder::new(None),
            |storage| storage.map_builder(keys),
        )
    }
    /// Materialize a selected descendant after charging its historical result walk.
    #[inline(always)]
    pub(super) fn selected_value(
        &self,
        value: &Value,
        expression: &Expr,
    ) -> Result<Value, super::Diagnostic> {
        if let Some(result) = value.cloned_scalar() {
            result.account_nodes(&mut 0, self.meter)?;
            return Ok(result);
        }
        let result = value.clone();
        result.account_nodes(&mut 0, self.meter)?;
        let result = self.generic_ingress(result);
        Ok(if self.runtime_active() {
            self.normalize(result, expression)
        } else {
            result
        })
    }
    #[inline(always)]
    pub(super) fn literal_value(&self, value: Value, sort: &Sort) -> Value {
        match self.storage {
            Some(storage) => storage.pack(value, sort),
            None => value,
        }
    }
    #[inline(always)]
    pub(super) fn generic_ingress(&self, value: Value) -> Value {
        if value.is_scalar() {
            return value;
        }
        if self.storage.is_some_and(StorageContext::is_generic) {
            value.into_generic()
        } else {
            value
        }
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "scalar_storage_tests.rs"]
mod scalar_tests;

#[cfg(test)]
#[path = "forward_storage_tests.rs"]
mod forward_tests;

#[cfg(test)]
#[path = "policy_storage_tests.rs"]
mod policy_tests;

#[cfg(test)]
#[path = "context_layout_tests.rs"]
mod context_layout_tests;

#[cfg(test)]
#[path = "ingress_tests.rs"]
mod ingress_tests;

#[cfg(not(test))]
impl<'a> Context<'a, Value> {
    #[inline(always)]
    pub(super) fn normalize(&self, value: Value, _expression: &Expr) -> Value {
        value
    }
    #[inline(always)]
    pub(crate) fn with_binding_sorts(self, _sorts: &'a [Sort]) -> Self {
        self
    }
    #[inline(always)]
    pub(super) fn result_sort(&self, _expression: &Expr) -> Option<Arc<Sort>> {
        None
    }
    #[inline(always)]
    pub(super) fn with_typed_binding<R>(
        &mut self,
        value: Value,
        _sort: Option<&Sort>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.with_binding(value, f)
    }
    #[inline(always)]
    pub(super) fn with_typed_frame<R>(
        &mut self,
        values: Vec<Value>,
        _sorts: Option<Vec<Sort>>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.with_frame(values, f)
    }
}
