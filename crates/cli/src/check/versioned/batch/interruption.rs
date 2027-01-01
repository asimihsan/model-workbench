use super::*;

struct DisconnectAfterBytes(usize);

impl Write for DisconnectAfterBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0 == 0 {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "reader closed"));
        }
        let written = self.0.min(bytes.len());
        self.0 -= written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct DisconnectOnFlush;

impl Write for DisconnectOnFlush {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "reader closed on flush",
        ))
    }
}

#[cfg(feature = "shared-safety-study")]
#[test]
fn interrupted_shared_output_does_not_publish_buffered_sibling_traces() {
    interrupt_batch(true, NonZeroUsize::MIN);
}

#[cfg(feature = "shared-safety-study")]
#[test]
fn interrupted_parallel_shared_output_leaves_later_witnesses_unpublished() {
    interrupt_batch(true, NonZeroUsize::new(2).unwrap());
}

#[test]
fn interrupted_sequential_output_does_not_publish_later_traces() {
    interrupt_batch(false, NonZeroUsize::MIN);
}

#[test]
fn interrupted_parallel_output_does_not_publish_other_workers_traces() {
    interrupt_batch(false, NonZeroUsize::new(2).unwrap());
}

fn interrupt_batch(share_safety: bool, jobs: NonZeroUsize) {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("interruption.model");
    let source = r"
model Interrupt {
    var ready: Bool
    init { not ready }
    invariant First = ready
    invariant Later = ready
    scenario S {}
    scenario T {}
    check First in S
    check Later in S
    check First in T
    check Later in T
}
";
    std::fs::write(&model, source).unwrap();
    let description =
        model_workbench::describe(&model_workbench::prepare(source).unwrap()).unwrap();
    let name = |index: usize| crate::check::trace_output::batch_name(&description.queries[index]);
    let request = |trace_dir| Request {
        model: model.clone(),
        output: crate::check::Output::Json,
        share_safety,
        jobs,
        solver: None,
        options: CheckOptions::default(),
        trace_dir: Some(trace_dir),
        filters: BatchFilters::default(),
    };
    let full = dir.path().join("full");
    let mut bytes = Vec::new();
    run(&mut bytes, request(full.clone())).unwrap();
    for index in 0..4 {
        assert!(full.join(name(index)).is_file());
    }

    // A writer may split the header across any number of write calls.
    let rows = b",\"rows\":[";
    let header_end = bytes
        .windows(rows.len())
        .position(|part| part == rows)
        .unwrap()
        + rows.len();
    for (directory, limit, first_trace) in [
        ("header", header_end - 1, false),
        ("before-row", header_end, true),
        ("inside-row", header_end + 1, true),
    ] {
        let partial = dir.path().join(directory);
        let error = run(DisconnectAfterBytes(limit), request(partial.clone())).unwrap_err();
        assert!(
            error.message.contains("reader closed"),
            "{directory}: {error:?}"
        );
        assert_eq!(partial.join(name(0)).is_file(), first_trace, "{directory}");
        for index in 1..4 {
            assert!(!partial.join(name(index)).exists(), "{directory}: {index}");
        }
    }

    let flushed = dir.path().join("flushed");
    let error = run(DisconnectOnFlush, request(flushed.clone())).unwrap_err();
    assert!(error.message.contains("reader closed on flush"));
    assert!(flushed.join(name(0)).is_file());
    for index in 1..4 {
        assert!(!flushed.join(name(index)).exists());
    }
}

// An accepting buffered writer can first report a failure when draining totals.
#[derive(Default)]
struct RejectSummary(Vec<u8>);

impl Write for RejectSummary {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.0.starts_with(b"queries=")
            || self
                .0
                .windows(9)
                .any(|s| s == b"\"totals\":" || s == b"\nqueries=")
        {
            return Err(io::Error::other("summary not delivered"));
        }
        self.0.clear();
        Ok(())
    }
}

#[test]
fn batch_completion_requires_delivering_totals() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("summary.model");
    std::fs::write(&model, "model Summary { var ready: Bool init { ready } invariant Safe = ready scenario S {} scenario T {} check Safe in S check Safe in T }").unwrap();
    for json in [false, true] {
        let error = crate::check::run_batch(
            RejectSummary::default(),
            crate::check::BatchRequest {
                model: model.clone(),
                output: if json {
                    crate::check::BatchOutput::Json
                } else {
                    crate::check::BatchOutput::Text
                },
                quality: false,
                jobs: std::num::NonZeroUsize::MIN,
                options: CheckOptions::default(),
                trace_dir: None,
                filters: BatchFilters::default(),
            },
        )
        .unwrap_err();
        assert!(error.message.contains("summary not delivered"), "{error:?}");
        let jobs = NonZeroUsize::new(2).unwrap();
        let error = run(
            RejectSummary::default(),
            Request {
                model: model.clone(),
                output: crate::check::Output::select(json),
                share_safety: false,
                jobs,
                solver: None,
                options: CheckOptions::default(),
                trace_dir: None,
                filters: BatchFilters::default(),
            },
        )
        .unwrap_err();
        assert!(error.message.contains("summary not delivered"), "{error:?}");
        #[cfg(feature = "behavioral-reduction-study")]
        {
            use crate::check::reduced::batch;
            let error = batch::run(
                RejectSummary::default(),
                batch::Request {
                    model: model.clone(),
                    output: crate::check::Output::select(json),
                    share_safety: false,
                    jobs,
                    classes: Vec::new(),
                    work_limit: None,
                    analysis_work_limit: None,
                    binding_strategy: None,
                    empty_cache_limits: None,
                    trace_dir: None,
                    filters: BatchFilters::default(),
                },
            )
            .unwrap_err();
            assert!(error.message.contains("summary not delivered"), "{error:?}");
        }
    }
}

#[test]
fn interrupted_quality_output_does_not_publish_later_workers_traces() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("quality-interruption.model");
    std::fs::write(
        &model,
        "model Interrupt { var ready: Bool init { not ready }
         invariant Safe = ready scenario S {} scenario T {} scenario U {}
         check Safe in S check Safe in T check Safe in U }",
    )
    .unwrap();
    for jobs in [1, 2, 8] {
        let traces = dir.path().join(jobs.to_string());
        let error = crate::check::run_batch(
            DisconnectOnFlush,
            crate::check::BatchRequest {
                model: model.clone(),
                options: CheckOptions::default(),
                trace_dir: Some(traces.clone()),
                filters: BatchFilters::default(),
                output: crate::check::BatchOutput::Text,
                quality: true,
                jobs: NonZeroUsize::new(jobs).unwrap(),
            },
        )
        .unwrap_err();
        assert!(
            error.message.contains("reader closed on flush"),
            "{error:?}"
        );
        let mut traces = std::fs::read_dir(traces).unwrap();
        assert_eq!(
            traces.next().unwrap().unwrap().file_name(),
            "S-Safe.trace.json"
        );
        assert!(traces.next().is_none());
    }
}
