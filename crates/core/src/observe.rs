//! Optional, synchronous phase boundaries. Observers own timing and storage.
//!
//! The default build compiles boundaries to no-ops. Enable `instrumentation`
//! only in a diagnostic driver; no clocks or profiler dependencies enter core.

use std::rc::Rc;

/// A nested portion of real model preparation or execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Parse,
    Elaborate,
    Generation,
    /// Physical canonical-layout preparation, independent of semantic work.
    Layout,
    /// Query work within one admitted configuration, excluding nested phases.
    Instance,
    Initialization,
    Successors,
    Fairness,
    Replay,
    #[cfg(feature = "instrumentation")]
    ComparisonPreflight,
    #[cfg(feature = "instrumentation")]
    Declarations,
    #[cfg(feature = "instrumentation")]
    TemporalGraph,
    #[cfg(feature = "instrumentation")]
    TemporalContinuation,
    #[cfg(feature = "instrumentation")]
    TemporalSuffix,
    #[cfg(feature = "instrumentation")]
    TemporalScc,
    #[cfg(feature = "instrumentation")]
    TemporalWitness,
}

/// Balanced boundaries, including when a checked operation fails or unwinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Begin(Phase),
    End(Phase),
}

/// An observer is local to the invoking thread and must not panic.
pub type Observer = Rc<dyn Fn(Event)>;

#[cfg(feature = "instrumentation")]
mod enabled {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
    }

    struct Restore(Option<Observer>);

    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVER.with(|slot| slot.replace(self.0.take()));
        }
    }

    /// Install an observer for this call, restoring the prior one on unwind.
    pub fn with_observer<R>(observer: Observer, run: impl FnOnce() -> R) -> R {
        let _restore = Restore(OBSERVER.with(|slot| slot.replace(Some(observer))));
        run()
    }

    /// Guard closes its boundary before the surrounding operation returns.
    pub struct Guard {
        observer: Option<Observer>,
        phase: Phase,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            if let Some(observer) = &self.observer {
                observer(Event::End(self.phase));
            }
        }
    }

    /// Open a balanced phase. Retain the guard through the measured operation.
    pub fn span(phase: Phase) -> Guard {
        let observer = OBSERVER.with(|slot| slot.borrow().clone());
        if let Some(observer) = &observer {
            observer(Event::Begin(phase));
        }
        Guard { observer, phase }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn nesting_and_unwind_restore_the_observer() {
            let outer = Rc::new(RefCell::new(Vec::new()));
            let inner = Rc::new(RefCell::new(Vec::new()));
            let record = |events: &Rc<RefCell<Vec<Event>>>| {
                let events = Rc::clone(events);
                Rc::new(move |event| events.borrow_mut().push(event)) as Observer
            };
            with_observer(record(&outer), || {
                let _parse = span(Phase::Parse);
                let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    with_observer(record(&inner), || {
                        let _replay = span(Phase::Replay);
                        panic!("diagnostic workload failed");
                    });
                }));
                assert!(failed.is_err());
                let _elaborate = span(Phase::Elaborate);
            });
            let _unobserved = span(Phase::Fairness);
            assert_eq!(
                *outer.borrow(),
                [
                    Event::Begin(Phase::Parse),
                    Event::Begin(Phase::Elaborate),
                    Event::End(Phase::Elaborate),
                    Event::End(Phase::Parse)
                ]
            );
            assert_eq!(
                *inner.borrow(),
                [Event::Begin(Phase::Replay), Event::End(Phase::Replay)]
            );
        }
    }
}

#[cfg(not(feature = "instrumentation"))]
mod enabled {
    use super::*;

    pub struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {}
    }

    #[inline(always)]
    pub fn span(_: Phase) -> Guard {
        Guard
    }

    #[inline(always)]
    pub fn with_observer<R>(_: Observer, run: impl FnOnce() -> R) -> R {
        run()
    }
}

pub use enabled::{Guard, span, with_observer};
