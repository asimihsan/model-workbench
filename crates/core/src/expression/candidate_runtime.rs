//! Candidate-only runtime typing. Production constructors already own sorts.
use super::*;
use crate::budget::StaticTypeBudget;
use std::{cell::Cell, collections::HashMap};

/// Runtime values alone cannot recover a collection's universe (especially an
/// empty collection). Carry the checked declaration sorts alongside the slots.
pub(crate) struct RuntimeTypes<'a> {
    pub constants: &'a [Sort],
    pub current: &'a [Sort],
    pub next: &'a [Sort],
    pub bindings: Cow<'a, [Sort]>,
    environment: Cell<Option<usize>>,
}
impl<'a> RuntimeTypes<'a> {
    pub fn new(constants: &'a [Sort], current: &'a [Sort], next: &'a [Sort]) -> Self {
        Self {
            constants,
            current,
            next,
            bindings: Cow::Borrowed(&[]),
            environment: Cell::new(None),
        }
    }
}

struct TypeEnvironment {
    constants: Vec<Sort>,
    current: Vec<Sort>,
    next: Vec<Sort>,
    bindings: Vec<Sort>,
}

type SortCache = HashMap<(usize, usize), Option<Arc<Sort>>>;
pub(super) struct TypeMetadata {
    sorts: RefCell<SortCache>,
    environments: RefCell<Vec<TypeEnvironment>>,
    pub(super) retained_types: Cell<usize>,
    typing: StaticTypeBudget,
}
impl TypeMetadata {
    // Intern each declared frame once per runtime Context. Hot reads use a
    // small integer; repeated expression evaluation never clones whole frames.
    fn environment(&self, types: &RuntimeTypes<'_>) -> Option<usize> {
        if let Some(id) = types.environment.get() {
            return Some(id);
        }
        let mut environments = self.environments.borrow_mut();
        let id = if let Some(id) = environments.iter().position(|env| {
            env.constants == types.constants
                && env.current == types.current
                && env.next == types.next
                && env.bindings.as_slice() == types.bindings.as_ref()
        }) {
            id
        } else {
            if environments.len() >= 256 {
                return None;
            }
            if !self.retain_types_iter(
                types
                    .constants
                    .iter()
                    .chain(types.current)
                    .chain(types.next)
                    .chain(types.bindings.iter()),
            ) {
                return None;
            }
            let id = environments.len();
            environments.push(TypeEnvironment {
                constants: types.constants.to_vec(),
                current: types.current.to_vec(),
                next: types.next.to_vec(),
                bindings: types.bindings.to_vec(),
            });
            id
        };
        types.environment.set(Some(id));
        Some(id)
    }
    fn retain_types(&self, sorts: &[Sort]) -> bool {
        self.retain_types_iter(sorts.iter())
    }
    fn retain_types_iter<'a>(&self, sorts: impl Iterator<Item = &'a Sort>) -> bool {
        let mut nodes = 0usize;
        let mut stack = Vec::new();
        for root in sorts {
            stack.push(root);
            while let Some(sort) = stack.pop() {
                nodes += 1;
                if nodes > 16384 - self.retained_types.get() {
                    return false;
                }
                match sort {
                    Sort::Record(fields) => {
                        if fields.len() > 16384 - self.retained_types.get() - nodes {
                            return false;
                        }
                        stack.extend(fields);
                    }
                    Sort::Set(item) | Sort::Seq(item, _) => stack.push(item),
                    Sort::Map(keys, values) => {
                        stack.push(keys);
                        stack.push(values);
                    }
                    _ => {}
                }
            }
        }
        self.retained_types.set(self.retained_types.get() + nodes);
        true
    }
    fn sort(&self, expression: &Expr, types: &RuntimeTypes<'_>) -> Option<Arc<Sort>> {
        let environment = self.environment(types)?;
        let key = (std::ptr::from_ref(expression) as usize, environment);
        if let Some(sort) = self.sorts.borrow().get(&key) {
            return sort.clone();
        }
        // This is optional physical preparation, never another modeled type
        // check. Exhaustion selects Generic and is not exposed as a diagnostic.
        if self.sorts.borrow().len() >= 4096 {
            return None;
        }
        let mut cx = Context {
            constants: types.constants,
            current: crate::expression::Current::Slice(types.current),
            next: types.next,
            bindings: types.bindings.to_vec(),
            scope: Default::default(),
            meter: None,
            typing: Some(&self.typing),
            runtime: Default::default(),
            storage: None,
        };
        let result = expression
            .sort(&mut cx)
            .ok()
            .filter(|sort| self.retain_types(std::slice::from_ref(sort)))
            .map(Arc::new);
        self.sorts.borrow_mut().insert(key, result.clone());
        result
    }
}
impl TypeMetadata {
    pub(super) fn new() -> Self {
        Self {
            sorts: RefCell::new(HashMap::new()),
            environments: RefCell::new(vec![]),
            retained_types: Cell::new(0),
            typing: StaticTypeBudget::new(),
        }
    }
}
impl StorageContext {
    pub(crate) fn runtime_types<'a>(
        &self,
        constants: &'a [Sort],
        current: &'a [Sort],
        next: &'a [Sort],
    ) -> RuntimeFrame<'a> {
        self.metadata.as_ref()?;
        Some(Box::new(RuntimeTypes::new(constants, current, next)))
    }
    fn sort(&self, expression: &Expr, types: &RuntimeTypes<'_>) -> Option<Arc<Sort>> {
        self.metadata.as_ref()?.sort(expression, types)
    }
    fn dense_sets_enabled(&self) -> bool {
        self.layouts
            .as_ref()
            .is_some_and(|layouts| layouts.borrow().dense_sets_enabled())
    }
}
impl<'a> Context<'a, Value> {
    #[inline(always)]
    pub(in crate::expression) fn normalize(&self, value: Value, expression: &Expr) -> Value {
        // Production constructors already choose their storage at typed entry
        // points. Every non-literal result is therefore an identity operation;
        // avoid sending even collection values through another aggregate ABI.
        if !matches!(expression, Expr::Literal(..))
            && self
                .storage
                .is_some_and(|storage| storage.layouts.is_some() && storage.metadata.is_none())
        {
            return value;
        }
        if value.is_scalar() {
            return value;
        }
        self.normalize_collection(value, expression)
    }
    pub(super) fn normalize_collection(&self, value: Value, expression: &Expr) -> Value {
        match self.storage {
            Some(storage) if storage.layouts.is_none() => value.into_generic(),
            // The unpromoted set class needs neither a result-sort cache entry
            // nor a universe layout. Existing mixed-backend inputs stay valid.
            Some(storage)
                if matches!(value.kind(), crate::ValueRef::Set(_))
                    && !storage.dense_sets_enabled() =>
            {
                value
            }
            // Literals carry their complete declaration type. Production map
            // packing therefore needs no runtime expression-type framework.
            Some(storage) if let Expr::Literal(sort, _) = expression => storage.pack(value, sort),
            // These operators forward a value without changing its collection
            // contents. Constructors, decoders and updates normalize the owned
            // result once. Public Generic inputs may remain Generic here: their
            // declared universe is still available to later constructors, and
            // no representation invariant or validation depends on packing.
            Some(_)
                if matches!(
                    expression,
                    Expr::Read(_)
                        | Expr::If(..)
                        | Expr::Field(..)
                        | Expr::Get(..)
                        | Expr::Head(_)
                        | Expr::Call(..)
                ) =>
            {
                value
            }
            // Candidate sets may promote nested values using runtime types.
            // Production keeps already Generic forwarded/nested maps Generic;
            // direct builders, literals and decoders remain typed boundaries.
            Some(storage) => match self.result_sort(expression) {
                Some(sort) => storage.pack(value, &sort),
                None => value,
            },
            None => value,
        }
    }
    #[inline(always)]
    pub(crate) fn with_binding_sorts(mut self, sorts: &'a [Sort]) -> Self {
        // Production has no runtime type frame. Keep that identity builder in
        // its caller rather than copying the whole Context through another ABI.
        if self.runtime.is_none() {
            return self;
        }
        self.set_binding_sorts(sorts);
        self
    }
    fn set_binding_sorts(&mut self, sorts: &'a [Sort]) {
        if let Some(types) = &mut self.runtime {
            types.bindings = Cow::Borrowed(sorts);
            types.environment.set(None);
        }
    }
    pub(in crate::expression) fn result_sort(&self, expression: &Expr) -> Option<Arc<Sort>> {
        let runtime = self.runtime.as_ref()?;
        if runtime.bindings.len() != self.bindings.len() {
            return None;
        }
        self.storage?.sort(expression, runtime)
    }
    pub(in crate::expression) fn with_typed_binding<R>(
        &mut self,
        value: Value,
        sort: Option<&Sort>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self.runtime.is_none() {
            return self.with_binding(value, f);
        }
        // Missing metadata disables packing inside this scope rather than
        // guessing a universe from the values observed at runtime.
        let missing = sort.is_none();
        let saved = if missing { self.runtime.take() } else { None };
        let environment = self
            .runtime
            .as_ref()
            .and_then(|types| types.environment.take());
        if let (Some(types), Some(sort)) = (&mut self.runtime, sort) {
            types.bindings.to_mut().push(sort.clone());
        }
        let result = self.with_binding(value, f);
        if let Some(types) = &mut self.runtime {
            types.bindings.to_mut().pop();
            types.environment.set(environment);
        }
        if missing {
            self.runtime = saved;
        }
        result
    }
    pub(in crate::expression) fn with_typed_frame<R>(
        &mut self,
        values: Vec<Value>,
        sorts: Option<Vec<Sort>>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self.runtime.is_none() {
            return self.with_frame(values, f);
        }
        let saved = if sorts.is_none() {
            self.runtime.take()
        } else {
            None
        };
        let environment = self
            .runtime
            .as_ref()
            .and_then(|types| types.environment.take());
        let caller = match (&mut self.runtime, sorts) {
            (Some(types), Some(sorts)) => {
                Some(std::mem::replace(&mut types.bindings, Cow::Owned(sorts)))
            }
            _ => None,
        };
        let result = self.with_frame(values, f);
        if let (Some(types), Some(caller)) = (&mut self.runtime, caller) {
            types.bindings = caller;
            types.environment.set(environment);
        }
        if saved.is_some() {
            self.runtime = saved;
        }
        result
    }
}
