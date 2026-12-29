use super::*;

struct DisconnectAfterHeader(usize);

impl Write for DisconnectAfterHeader {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0 == 2 {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "reader closed"));
        }
        self.0 += 1;
        Ok(bytes.len())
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
    check First in S
    check Later in S
}
";
    std::fs::write(&model, source).unwrap();
    let description =
        model_workbench::describe(&model_workbench::prepare(source).unwrap()).unwrap();
    let name = |index: usize| crate::check::trace_output::batch_name(&description.queries[index]);
    let request = |trace_dir| Request {
        model: model.clone(),
        json: true,
        share_safety,
        jobs,
        solver: None,
        options: CheckOptions::default(),
        trace_dir: Some(trace_dir),
        filters: BatchFilters::default(),
    };
    let full = dir.path().join("full");
    run(Vec::new(), request(full.clone())).unwrap();
    assert!(full.join(name(0)).is_file());
    assert!(full.join(name(1)).is_file());

    let partial = dir.path().join("partial");
    let error = run(DisconnectAfterHeader(0), request(partial.clone())).unwrap_err();
    assert!(error.message.contains("reader closed"));
    assert!(partial.join(name(0)).is_file());
    assert!(!partial.join(name(1)).exists());

    let flushed = dir.path().join("flushed");
    let error = run(DisconnectOnFlush, request(flushed.clone())).unwrap_err();
    assert!(error.message.contains("reader closed on flush"));
    assert!(flushed.join(name(0)).is_file());
    assert!(!flushed.join(name(1)).exists());
}
