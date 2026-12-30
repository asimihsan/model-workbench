//! Synchronous counts from the ordered sensitivity retirement path.
use std::{cell::RefCell, rc::Rc};

use crate::Outcome;

use super::{RuleSensitivityCell, RuleSensitivityEvidence};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuleSensitivityProgress {
    pub planned_cells: usize,
    /// All processed slots, including those that could not be started.
    pub processed_cells: usize,
    /// Checks that returned a definitive outcome.
    pub completed_checks: usize,
    pub verified_replays: usize,
    pub charged_work: u64,
}

type Observer = Rc<dyn Fn(RuleSensitivityProgress)>;

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

/// Observe progress during a synchronous sensitivity operation. Counts
/// appear on the coordinating thread in declaration order, after search
/// and replay for that cell are accounted for. Workers never call the
/// observer. A nested scope restores the previous observer when it ends.
pub fn with_rule_sensitivity_progress<R>(
    observer: impl Fn(RuleSensitivityProgress) + 'static,
    run: impl FnOnce() -> R,
) -> R {
    let previous = OBSERVER.with(|slot| slot.replace(Some(Rc::new(observer))));
    let _restore = Restore(previous);
    run()
}

struct Restore(Option<Observer>);

impl Drop for Restore {
    fn drop(&mut self) {
        OBSERVER.with(|slot| slot.replace(self.0.take()));
    }
}

pub(super) struct Progress {
    report: RuleSensitivityProgress,
    observer: Option<Observer>,
}

impl Progress {
    pub(super) fn new(planned_cells: usize) -> Self {
        let progress = Self {
            report: RuleSensitivityProgress {
                planned_cells,
                ..Default::default()
            },
            observer: OBSERVER.with(|slot| slot.borrow().clone()),
        };
        progress.emit();
        progress
    }

    pub(super) fn retire(&mut self, cell: &RuleSensitivityCell, charged_work: u64) {
        if self.observer.is_none() {
            return;
        }
        self.report.processed_cells += 1;
        self.report.completed_checks += usize::from(
            cell.check
                .as_ref()
                .and_then(|checked| checked.result.as_ref().ok())
                .is_some_and(|report| report.outcome != Outcome::Cutoff),
        );
        self.report.verified_replays += usize::from(matches!(
            cell.evidence,
            RuleSensitivityEvidence::Verified { .. }
        ));
        self.report.charged_work = charged_work;
        self.emit();
    }

    fn emit(&self) {
        if let Some(observer) = &self.observer {
            // Work launched by an observer belongs to its own operation.
            let _restore = Restore(OBSERVER.with(RefCell::take));
            observer(self.report);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_scope_restores_the_caller_observer() {
        let outer = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&outer);
        with_rule_sensitivity_progress(
            move |progress| {
                received.borrow_mut().push(progress.planned_cells);
            },
            || {
                Progress::new(2);
                with_rule_sensitivity_progress(
                    |progress| assert_eq!(progress.planned_cells, 3),
                    || {
                        Progress::new(3);
                    },
                );
                Progress::new(4);
            },
        );
        Progress::new(5);
        assert_eq!(*outer.borrow(), [2, 4]);
    }
    #[test]
    fn checks_started_by_an_observer_do_not_reenter_the_same_observer() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&calls);
        with_rule_sensitivity_progress(
            move |progress| {
                received.borrow_mut().push(progress.planned_cells);
                if progress.planned_cells == 2 {
                    Progress::new(3);
                    with_rule_sensitivity_progress(
                        |inner| assert_eq!(inner.planned_cells, 4),
                        || {
                            Progress::new(4);
                        },
                    );
                }
            },
            || {
                Progress::new(2);
                Progress::new(5);
            },
        );
        assert_eq!(*calls.borrow(), [2, 5]);
    }
}
