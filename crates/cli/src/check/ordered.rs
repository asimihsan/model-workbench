//! Run independent units of work with one outstanding result per worker.

use std::{
    io,
    num::NonZeroUsize,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::sync_channel,
    },
    thread,
};

use model_workbench::Diagnostic;

use crate::args;

pub(crate) const MAX_JOBS: usize = 8;

#[derive(Debug)]
pub(super) enum Failure<E> {
    Start(io::Error),
    WorkerStopped,
    WorkerPanicked,
    Output(E),
}

pub(super) fn diagnostic(failure: Failure<Diagnostic>) -> Diagnostic {
    match failure {
        Failure::Start(error) => args::input(format!("cannot start a batch worker: {error}")),
        Failure::WorkerStopped => args::input("a batch worker stopped before returning a result"),
        Failure::WorkerPanicked => args::input("a batch worker panicked"),
        Failure::Output(error) => error,
    }
}

#[cfg(any(
    feature = "behavioral-reduction-study",
    feature = "shared-safety-study"
))]
pub(super) fn candidate_groups(
    plan: &model_workbench::BatchCheckPlan,
) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let count = plan.selection().indices.len();
    let mut start = 0;
    std::iter::from_fn(move || {
        if start >= count {
            return None;
        }
        let end = start + plan.proposed_group_len(start);
        let range = start..end;
        start = end;
        Some(range)
    })
}

pub(super) fn visit<R: Send, E, Check: FnMut(usize) -> R>(
    count: usize,
    jobs: NonZeroUsize,
    prepare: impl Fn() -> Check + Sync,
    emit: impl FnMut(usize, R) -> Result<(), E>,
) -> Result<(), Failure<E>> {
    visit_stoppable(
        count,
        jobs,
        || {
            let mut check = prepare();
            move |index, _: &AtomicBool| check(index)
        },
        emit,
    )
}

#[cfg(any(
    test,
    feature = "behavioral-reduction-study",
    feature = "shared-safety-study"
))]
pub(super) fn collect_until_stopped<R>(
    mut rows: impl Iterator<Item = R>,
    stop: &AtomicBool,
) -> Vec<R> {
    std::iter::from_fn(|| {
        if stop.load(Ordering::Acquire) {
            None
        } else {
            rows.next()
        }
    })
    .collect()
}

struct StopOnExit<'a>(&'a AtomicBool);

impl Drop for StopOnExit<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub(super) fn visit_stoppable<R: Send, E, Check: FnMut(usize, &AtomicBool) -> R>(
    count: usize,
    jobs: NonZeroUsize,
    prepare: impl Fn() -> Check + Sync,
    mut emit: impl FnMut(usize, R) -> Result<(), E>,
) -> Result<(), Failure<E>> {
    let workers = jobs.get().min(count);
    let prepare = &prepare;
    let stop = &AtomicBool::new(false);
    thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        let outcome = (|| {
            let mut lanes = Vec::with_capacity(workers);
            // Stop in-flight groups before dropping their channels and
            // joining the workers, including while unwinding a writer panic.
            let _stop_on_exit = StopOnExit(stop);
            for _ in 0..workers {
                let (submit, receive) = sync_channel(1);
                let (complete, result) = sync_channel(0);
                let worker = thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        let mut check = None;
                        let worker = catch_unwind(AssertUnwindSafe(|| {
                            while let Ok(index) = receive.recv() {
                                if stop.load(Ordering::Acquire) {
                                    break;
                                }
                                let result = check.get_or_insert_with(prepare)(index, stop);
                                if complete.send(result).is_err() {
                                    break;
                                }
                            }
                        }));
                        if let Err(payload) = worker {
                            stop.store(true, Ordering::Release);
                            resume_unwind(payload);
                        }
                    })
                    .map_err(Failure::Start)?;
                handles.push(worker);
                lanes.push((submit, result));
            }

            for (index, (submit, _)) in lanes.iter().enumerate() {
                if stop.load(Ordering::Acquire) {
                    return Err(Failure::WorkerPanicked);
                }
                submit.send(index).map_err(|_| Failure::WorkerStopped)?;
            }
            for index in 0..count {
                let (submit, receive) = &lanes[index % workers];
                let result = receive.recv().map_err(|_| Failure::WorkerStopped)?;
                if stop.load(Ordering::Acquire) {
                    return Err(Failure::WorkerPanicked);
                }
                emit(index, result).map_err(Failure::Output)?;
                if stop.load(Ordering::Acquire) {
                    return Err(Failure::WorkerPanicked);
                }
                // A worker only gets another row after its previous result is
                // written. Dropping these channels cancels new work on error.
                if let Some(next) = index.checked_add(workers).filter(|&next| next < count) {
                    submit.send(next).map_err(|_| Failure::WorkerStopped)?;
                }
            }
            Ok(())
        })();
        let mut panicked = false;
        for worker in handles {
            panicked |= worker.join().is_err();
        }
        match outcome {
            Ok(()) | Err(Failure::WorkerStopped) if panicked => Err(Failure::WorkerPanicked),
            outcome => outcome,
        }
    })
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        sync::{Barrier, Condvar, Mutex},
        time::{Duration, Instant},
    };

    use super::*;

    #[test]
    fn emits_in_order_when_a_later_worker_finishes_first() {
        let sync = Barrier::new(2);
        let finished = Mutex::new(Vec::new());
        let mut written = Vec::new();
        visit(
            9,
            NonZeroUsize::new(2).unwrap(),
            || {
                let local = Cell::new(0);
                let (sync, finished) = (&sync, &finished);
                move |index| {
                    if index == 0 {
                        sync.wait();
                    }
                    finished.lock().unwrap().push(index);
                    if index == 1 {
                        sync.wait();
                    }
                    local.set(local.get() + 1);
                    (index, local.get())
                }
            },
            |index, value| {
                assert_eq!(value, (index, index / 2 + 1));
                written.push(index);
                Ok::<_, ()>(())
            },
        )
        .unwrap();
        let finished = finished.into_inner().unwrap();
        assert_eq!(finished[..2], [1, 0]);
        assert_eq!(written, (0..9).collect::<Vec<_>>());
    }

    #[test]
    fn every_three_worker_completion_order_emits_the_same_prefix() {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let ready = Condvar::new();
            let cursor = Mutex::new(0);
            let mut written = Vec::new();
            visit(
                order.len(),
                NonZeroUsize::new(order.len()).unwrap(),
                || {
                    |index| {
                        let mut current = ready
                            .wait_while(cursor.lock().unwrap(), |current| order[*current] != index)
                            .unwrap();
                        *current += 1;
                        ready.notify_all();
                        index
                    }
                },
                |index, result| {
                    assert_eq!(index, result);
                    written.push(result);
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
            assert_eq!(written, [0, 1, 2]);
        }
    }

    #[test]
    fn output_error_stops_dispatch_beyond_initial_rows() {
        let started = Barrier::new(4);
        let checked = Mutex::new(Vec::new());
        let result = visit(
            16,
            NonZeroUsize::new(4).unwrap(),
            || {
                |index| {
                    checked.lock().unwrap().push(index);
                    if index < 4 {
                        started.wait();
                    }
                }
            },
            |index, ()| {
                assert_eq!(index, 0);
                Err("closed output")
            },
        );
        assert!(matches!(result, Err(Failure::Output("closed output"))));
        let mut checked = checked.into_inner().unwrap();
        checked.sort_unstable();
        assert_eq!(checked, [0, 1, 2, 3]);
    }

    #[test]
    fn output_error_stops_fallback_queries_inside_an_in_flight_group() {
        let other_group_started = Barrier::new(2);
        let checked = Mutex::new(Vec::new());
        let result = visit_stoppable(
            2,
            NonZeroUsize::new(2).unwrap(),
            || {
                |group, stop: &AtomicBool| {
                    if group == 0 {
                        return Vec::new();
                    }
                    collect_until_stopped(
                        (0..3).inspect(|&row| {
                            checked.lock().unwrap().push(row);
                            if row == 0 {
                                other_group_started.wait();
                                let deadline = Instant::now() + Duration::from_secs(5);
                                while !stop.load(Ordering::Acquire) {
                                    assert!(Instant::now() < deadline, "worker was not cancelled");
                                    thread::yield_now();
                                }
                            }
                        }),
                        stop,
                    )
                }
            },
            |group, _| {
                assert_eq!(group, 0);
                other_group_started.wait();
                Err("closed output")
            },
        );
        assert!(matches!(result, Err(Failure::Output("closed output"))));
        assert_eq!(checked.into_inner().unwrap(), [0]);
    }

    #[test]
    fn panic_stops_before_a_later_result_is_emitted() {
        let mut written = Vec::new();
        let outcome = visit(
            4,
            NonZeroUsize::new(2).unwrap(),
            || |index| assert_ne!(index, 1, "injected worker panic"),
            |index, ()| {
                written.push(index);
                Ok::<_, ()>(())
            },
        );
        assert!(matches!(outcome, Err(Failure::WorkerPanicked)));
        assert!([0].starts_with(&written));
    }

    struct NotifyPanic<F: FnOnce()>(Option<F>);

    impl<F: FnOnce()> Drop for NotifyPanic<F> {
        fn drop(&mut self) {
            if thread::panicking()
                && let Some(notify) = self.0.take()
            {
                notify();
            }
        }
    }

    #[test]
    fn known_panic_prevents_refilling_an_earlier_worker() {
        let (stopped, detect) = std::sync::mpsc::channel();
        let detect = Mutex::new(detect);
        let both_started = Barrier::new(2);
        let checked = Mutex::new(Vec::new());
        let result = visit(
            4,
            NonZeroUsize::new(2).unwrap(),
            || {
                let cleanup = NotifyPanic(Some(|| stopped.send(()).unwrap()));
                let (detect, checked, both_started) = (&detect, &checked, &both_started);
                move |index| {
                    let _cleanup = &cleanup;
                    checked.lock().unwrap().push(index);
                    if index < 2 {
                        both_started.wait();
                    }
                    if index == 0 {
                        detect.lock().unwrap().recv().unwrap();
                    }
                    assert_ne!(index, 1, "injected worker panic");
                }
            },
            |_, ()| Ok::<_, ()>(()),
        );
        assert!(matches!(result, Err(Failure::WorkerPanicked)));
        let mut checked = checked.into_inner().unwrap();
        checked.sort_unstable();
        assert_eq!(checked, [0, 1]);
    }

    #[test]
    fn worker_cleanup_panic_cannot_report_a_successful_batch() {
        struct PanicOnDrop;

        impl Drop for PanicOnDrop {
            fn drop(&mut self) {
                panic!("injected worker cleanup failure");
            }
        }

        let result = visit(
            2,
            NonZeroUsize::new(2).unwrap(),
            || {
                let state = PanicOnDrop;
                move |_| {
                    let _state = &state;
                }
            },
            |_, ()| Ok::<_, ()>(()),
        );
        assert!(matches!(result, Err(Failure::WorkerPanicked)));
    }

    #[test]
    fn empty_batches_create_no_workers_and_one_worker_preserves_order() {
        let prepare = || -> fn(usize) -> usize { panic!("empty batch created a worker") };
        visit(0, NonZeroUsize::MIN, prepare, |_, _| Ok::<_, ()>(())).unwrap();
        let mut ordered = Vec::new();
        visit(
            3,
            NonZeroUsize::MIN,
            || |index| index,
            |_, result| {
                ordered.push(result);
                Ok::<_, ()>(())
            },
        )
        .unwrap();
        assert_eq!(ordered, [0, 1, 2]);
    }
}
