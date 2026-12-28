use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

#[cfg(feature = "branch-observation-study")]
mod branch_observation;
pub(crate) mod dependencies;
mod evaluation;
mod join;
mod membership;
mod queue;
mod relations;
mod storage;
mod structural;
mod typing;
pub(crate) use storage::{RuntimeFrame, StorageContext};

use crate::budget::{Meter, StaticTypeBudget};
use crate::{DomainError, Sort, Value};

#[derive(Clone, Copy, Debug)]
pub enum Read {
    Constant(usize),
    Current(usize),
    Next(usize),
    Binding(usize),
}

#[derive(Clone, Debug)]
pub enum Expr {
    Literal(Sort, Value),
    Read(Read),
    Eq(Box<Self>, Box<Self>),
    Not(Box<Self>),
    And(Vec<Self>),
    Or(Vec<Self>),
    If(Box<Self>, Box<Self>, Box<Self>),
    /// Mark entry to a selected typed source arm without charging another expression.
    #[cfg(feature = "branch-observation-study")]
    ObserveBranch(usize, u8, Box<Self>),
    /// Observe a Boolean result after evaluating the original expression.
    #[cfg(feature = "branch-observation-study")]
    ObserveCondition(usize, Box<Self>),
    All(Sort, Box<Self>),
    Any(Sort, Box<Self>),
    AllIn(Box<Self>, Box<Self>),
    AnyIn(Box<Self>, Box<Self>),
    Filter(Box<Self>, Box<Self>),
    FilterDomain(Sort, Box<Self>),
    MapEach(Box<Self>, Box<Self>),
    Tabulate(Sort, Box<Self>),
    Union(Box<Self>, Box<Self>),
    /// Join the final left column to the first right column, then drop both.
    Join(Box<Self>, Box<Self>, usize, usize),
    Subset(Box<Self>, Box<Self>),
    MakeSet(Sort, Vec<Self>),
    MakeMap(Sort, Sort, Vec<(Self, Self)>),
    MakeSeq(Sort, usize, Vec<Self>),
    Reachable(Box<Self>, Box<Self>),
    /// Whether a homogeneous atom relation contains no directed cycle.
    Acyclic(Box<Self>),
    /// Whether rows of values across total maps are pairwise distinct.
    AllDistinct(Vec<Self>),
    /// Arguments are evaluated once in the caller; the body sees a fresh binding frame.
    Call(Vec<Self>, Arc<Self>),
    Record(Vec<Self>),
    Field(Box<Self>, usize),
    Get(Box<Self>, Box<Self>),
    Put(Box<Self>, Box<Self>, Box<Self>),
    Contains(Box<Self>, Box<Self>),
    Insert(Box<Self>, Box<Self>),
    Head(Box<Self>),
    Length(Box<Self>),
    Less(Box<Self>, Box<Self>),
    Append(Box<Self>, Box<Self>, usize),
    QueueHasRoom(Box<Self>, usize),
    QueueCanTake(Box<Self>, Box<Self>, Box<Self>),
    RemoveFirst(Box<Self>, Box<Self>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diagnostic {
    InvalidRead,
    ConflictingScope,
    WorkLimit,
    /// More distinct states or values than a search can number.
    StateLimit,
    StaticTypingLimit,
    TypeMismatch,
    DuplicateWrite,
    InvalidLiteral,
    InvalidPinnedConstants,
    DuplicateKey,
    Domain(DomainError),
    EmptyHead,
    SequenceFull,
    MissingElement,
}

impl From<DomainError> for Diagnostic {
    fn from(error: DomainError) -> Self {
        Self::Domain(error)
    }
}

/// Current-state reads from either a flat input or the search's value pool.
pub(crate) enum Current<'a, T> {
    Slice(&'a [T]),
    Interned { ids: &'a [u32], values: &'a [Rc<T>] },
}

impl<T> Copy for Current<'_, T> {}

impl<T> Clone for Current<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Current<'_, T> {
    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        match self {
            Self::Slice(values) => values.get(index),
            Self::Interned { ids, values } => {
                let id = usize::try_from(*ids.get(index)?).ok()?;
                values.get(id).map(Rc::as_ref)
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Slice(values) => values.is_empty(),
            Self::Interned { ids, .. } => ids.is_empty(),
        }
    }
}

pub(crate) struct Context<'a, T> {
    pub constants: &'a [T],
    pub current: Current<'a, T>,
    pub next: &'a [T],
    pub bindings: Vec<T>,
    pub scope: BTreeMap<Arc<str>, usize>,
    pub meter: Option<&'a Meter>,
    pub typing: Option<&'a StaticTypeBudget>,
    // Zero-sized in production; only private candidate tests carry type frames.
    pub runtime: RuntimeFrame<'a>,
    pub storage: Option<&'a StorageContext>,
}

impl<T> Context<'_, T> {
    /// Runtime promotion exists only in the explicit private test candidate.
    #[inline(always)]
    fn runtime_active(&self) -> bool {
        #[cfg(test)]
        {
            self.runtime.is_some()
        }
        #[cfg(not(test))]
        {
            let _ = &self.runtime;
            false
        }
    }

    fn read(&self, read: Read) -> Result<&T, Diagnostic> {
        match read {
            Read::Constant(index) => self.constants.get(index),
            Read::Current(index) => self.current.get(index),
            Read::Next(index) => self.next.get(index),
            Read::Binding(index) => self.bindings.get(index),
        }
        .ok_or(Diagnostic::InvalidRead)
    }

    fn with_binding<R>(&mut self, value: T, f: impl FnOnce(&mut Self) -> R) -> R {
        self.bindings.push(value);
        let result = f(self);
        self.bindings.pop();
        result
    }
    fn with_frame<R>(&mut self, values: Vec<T>, f: impl FnOnce(&mut Self) -> R) -> R {
        let caller = std::mem::replace(&mut self.bindings, values);
        let result = f(self);
        self.bindings = caller;
        result
    }

    fn charge(&self) -> Result<(), Diagnostic> {
        if let Some(meter) = self.meter {
            meter.charge()?;
        }
        Ok(())
    }
}

pub(crate) fn require(actual: Sort, expected: &Sort) -> Result<(), Diagnostic> {
    if &actual == expected {
        Ok(())
    } else {
        Err(Diagnostic::TypeMismatch)
    }
}
