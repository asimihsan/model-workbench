mod step;

use std::cell::Cell;

use crate::Diagnostic;

/// Counts work shared across phases of one finite check or replay.
pub struct Meter {
    limit: Option<u64>,
    work: Cell<u64>,
    #[cfg(feature = "branch-observation-study")]
    branches: Cell<u64>,
}

impl Meter {
    pub fn new(limit: Option<u64>) -> Self {
        Self {
            limit,
            work: Cell::new(0),
            #[cfg(feature = "branch-observation-study")]
            branches: Cell::new(0),
        }
    }

    pub fn work(&self) -> u64 {
        self.work.get()
    }

    #[cfg(feature = "branch-observation-study")]
    pub(crate) fn enter_branch(&self, index: u8) {
        if let Some(bit) = 1u64.checked_shl(index.into()) {
            self.branches.set(self.branches.get() | bit);
        }
    }

    #[cfg(feature = "branch-observation-study")]
    pub fn observed_branches(&self) -> u64 {
        self.branches.get()
    }

    /// Pay an entire recorded cost or leave the meter untouched.
    pub(crate) fn try_charge(&self, cost: u64) -> bool {
        let Some(next) = self.work().checked_add(cost) else {
            return false;
        };
        if self.limit.is_some_and(|limit| next > limit) {
            return false;
        }
        self.work.set(next);
        true
    }

    pub fn charge(&self) -> Result<(), Diagnostic> {
        let (admitted, next_work) = step::charge_step!(self.work(), self.limit);
        if admitted {
            self.work.set(next_work);
            Ok(())
        } else {
            Err(Diagnostic::WorkLimit)
        }
    }
}

/// Bound recursive type checks over shared expression bodies before evaluation.
pub(crate) struct StaticTypeBudget {
    work: Meter,
    depth: Cell<usize>,
}

impl StaticTypeBudget {
    const WORK_LIMIT: u64 = 1 << 18;
    const DEPTH_LIMIT: usize = 32;

    pub fn new() -> Self {
        Self {
            work: Meter::new(Some(Self::WORK_LIMIT)),
            depth: Cell::new(0),
        }
    }

    pub fn enter(&self) -> Result<TypeFrame<'_>, Diagnostic> {
        if self.depth.get() >= Self::DEPTH_LIMIT {
            return Err(Diagnostic::StaticTypingLimit);
        }
        self.work
            .charge()
            .map_err(|_| Diagnostic::StaticTypingLimit)?;
        self.depth.set(self.depth.get() + 1);
        Ok(TypeFrame(&self.depth))
    }

    pub fn account_value(&self, value: &crate::Value) -> Result<(), Diagnostic> {
        value
            .account_nodes(&mut 0, Some(&self.work))
            .map_err(|error| {
                if error == Diagnostic::WorkLimit {
                    Diagnostic::StaticTypingLimit
                } else {
                    error
                }
            })
    }
}

pub(crate) struct TypeFrame<'a>(&'a Cell<usize>);

impl Drop for TypeFrame<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}
