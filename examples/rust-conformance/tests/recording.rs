use std::{error::Error, fs, io::Write, path::Path};

use inbox_conformance_example::{Inbox, Request};
use model_workbench::{
    Atom, Binding, Document, ExternalRecording, Instance, RecordedCommand, RecordingCheck,
    RecordingCompletion, RecordingOutcome, RecordingSchema, RecordingStop, SessionModel, Value,
    check_recording, decode_recording, prepare,
};
use model_workbench_conformance::{Trial, deletions};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const MODEL: &str = include_str!("../../durable-inbox/durable_inbox.model");
const MAPPING: &[u8] = include_bytes!("../mapping.json");
const ORIGINAL: &str = include_str!("../regressions/original.json");
const MINIMIZED: &str = include_str!("../regressions/minimized.json");
const SCENARIO: &str = "Safe";
const PROPERTY: &str = "AtMostOnce";
const LIMIT: u64 = 1_000_000;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
enum Identity {
    First,
    Second,
}

impl Identity {
    fn name(self) -> &'static str {
        match self {
            Self::First => "First",
            Self::Second => "Second",
        }
    }

    fn request(self) -> Request {
        match self {
            Self::First => Request::First,
            Self::Second => Request::Second,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "command", content = "request", rename_all = "snake_case")]
enum Command {
    Submit(Identity),
    Deliver(Identity),
    Crash,
    Restart,
}

impl Command {
    fn input(self) -> (&'static str, Vec<Binding>) {
        let argument =
            |identity: Identity| vec![Binding::new("request", atom("Request", identity.name()))];
        match self {
            Self::Submit(id) => ("submit", argument(id)),
            Self::Deliver(id) => ("deliver", argument(id)),
            Self::Crash => ("crash", vec![]),
            Self::Restart => ("restart", vec![]),
        }
    }

    fn execute(self, inbox: &mut Inbox) -> Result<&'static str, &'static str> {
        match self {
            Self::Submit(id) => inbox.submit(id.request()),
            Self::Deliver(id) => inbox.deliver(id.request()),
            Self::Crash => inbox.crash(),
            Self::Restart => inbox.restart(),
        }?;
        Ok("accepted")
    }
}

fn atom(sort: &str, name: &str) -> Value {
    Value::Atom(Atom {
        sort: sort.into(),
        name: name.into(),
    })
}

fn applications(first: &str, second: &str) -> Vec<Binding> {
    vec![Binding::new(
        "applications",
        Value::Map(vec![
            (atom("Request", "First"), atom("Count", first)),
            (atom("Request", "Second"), atom("Count", second)),
        ]),
    )]
}

fn observe(inbox: &Inbox) -> Vec<Binding> {
    let count = |request| match inbox
        .effect_log()
        .iter()
        .filter(|&&id| id == request)
        .count()
    {
        0 => "Never",
        1 => "Once",
        _ => "Repeated",
    };
    applications(count(Request::First), count(Request::Second))
}

struct Harness {
    document: Document,
    instance: Instance,
    mapping_sha256: String,
}

#[derive(Clone, Copy)]
enum Worker {
    Repaired,
    Volatile,
}

impl Worker {
    fn revision(self) -> &'static str {
        match self {
            Self::Repaired => "rust-inbox-repaired-v1",
            Self::Volatile => "rust-inbox-volatile-v1",
        }
    }
}

impl Harness {
    fn prepare() -> TestResult<Self> {
        let document = prepare(MODEL)?;
        let session = SessionModel::prepare(&document, SCENARIO, PROPERTY)?;
        let instance = session.bind(None, LIMIT)?.configuration().clone();
        let mapping_sha256 = Sha256::digest(MAPPING)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Self {
            document,
            instance,
            mapping_sha256,
        })
    }

    fn capture(
        &self,
        schedule: &[Command],
        worker: Worker,
        deadline_at: Option<usize>,
    ) -> Result<ExternalRecording, &'static str> {
        let mut inbox = Inbox::new(matches!(worker, Worker::Repaired));
        let mut recording = ExternalRecording {
            schema: RecordingSchema::V1,
            source_sha256: self.document.source_sha256().into(),
            scenario: SCENARIO.into(),
            property: PROPERTY.into(),
            instance: self.instance.clone(),
            implementation_revision: worker.revision().into(),
            mapping_revision: "rust-inbox-effects-v1".into(),
            mapping_sha256: self.mapping_sha256.clone(),
            initial: Some(observe(&inbox)),
            steps: Vec::with_capacity(schedule.len()),
            completion: RecordingCompletion::Complete,
        };
        for (position, &command) in schedule.iter().enumerate() {
            if deadline_at == Some(position) {
                recording.completion = RecordingCompletion::Interrupted;
                break;
            }
            let reply = command.execute(&mut inbox)?;
            let (command, arguments) = command.input();
            recording.steps.push(RecordedCommand {
                command: command.into(),
                arguments,
                reply: Some(reply.into()),
                destination: Some(observe(&inbox)),
            });
        }
        Ok(recording)
    }

    fn check(
        &self,
        bytes: &[u8],
        schedule: &[Command],
        expected_worker: Worker,
        limit: u64,
    ) -> TestResult<RecordingCheck> {
        let observed = decode_recording(bytes)?;
        let length_matches = match observed.completion {
            RecordingCompletion::Complete => observed.steps.len() == schedule.len(),
            RecordingCompletion::Interrupted => observed.steps.len() < schedule.len(),
        };
        if !length_matches
            || observed.implementation_revision != expected_worker.revision()
            || observed.property != PROPERTY
            || observed.instance != self.instance
            || !observed.steps.iter().zip(schedule).all(|(step, &command)| {
                let (name, arguments) = command.input();
                step.command == name && step.arguments == arguments
            })
        {
            return Err("recording belongs to another test case".into());
        }
        Ok(check_recording(
            &self.document,
            SCENARIO,
            MAPPING,
            bytes,
            limit,
        )?)
    }
}

fn duplicate_failure(report: &RecordingCheck, step_number: usize, other: &str) -> bool {
    let RecordingOutcome::Mismatch {
        step,
        observed,
        expected_examples,
    } = &report.result
    else {
        return false;
    };
    *step == step_number
        && report.completion == RecordingCompletion::Complete
        && observed.command.as_deref() == Some("deliver")
        && observed.arguments == Command::Deliver(Identity::First).input().1
        && observed.reply.as_deref() == Some("accepted")
        && observed.fields == applications("Repeated", other)
        && expected_examples.iter().any(|expected| {
            expected.action.as_deref() == Some("duplicate")
                && expected.reply.as_deref() == Some("accepted")
                && expected.fields == applications("Once", other)
        })
}

fn require_match(report: &RecordingCheck, length: usize) {
    assert!(
        matches!(&report.result, RecordingOutcome::Matched { steps, path }
        if *steps == length && path.steps.len() == length),
        "{:?}",
        report.result
    );
}

fn save_new(path: &Path, bytes: &[u8]) -> TestResult {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)?;
    Ok(())
}

fn retain_and_recheck(
    harness: &Harness,
    directory: &Path,
    name: &str,
    schedule: &[Command],
    worker: Worker,
    bytes: &[u8],
    report: &RecordingCheck,
) -> TestResult {
    let recording_file = directory.join(format!("{name}.recording.json"));
    let report_file = directory.join(format!("{name}.check.json"));
    save_new(&recording_file, bytes)?;
    save_new(&report_file, &serde_json::to_vec_pretty(report)?)?;
    let retained = fs::read(recording_file)?;
    let fresh = harness.capture(schedule, worker, None)?;
    assert_eq!(retained, serde_json::to_vec_pretty(&fresh)?);
    let rechecked = harness.check(&retained, schedule, worker, LIMIT)?;
    assert_eq!(
        fs::read(report_file)?,
        serde_json::to_vec_pretty(&rechecked)?
    );
    Ok(())
}

#[test]
fn saved_retry_regression_detects_and_explains_the_first_duplicate_effect() -> TestResult {
    let harness = Harness::prepare()?;
    let original: Vec<Command> = serde_json::from_str(ORIGINAL)?;
    let minimized: Vec<Command> = serde_json::from_str(MINIMIZED)?;
    let capture = harness.capture(&original, Worker::Volatile, None)?;
    let original_bytes = serde_json::to_vec_pretty(&capture)?;
    let original_report = harness.check(&original_bytes, &original, Worker::Volatile, LIMIT)?;
    assert_eq!(original.len(), 7);
    assert!(
        duplicate_failure(&original_report, 7, "Once"),
        "{original_report:?}"
    );

    let reduction = deletions::reduce(&original, 128, |candidate| {
        let Ok(capture) = harness.capture(candidate, Worker::Volatile, None) else {
            return Ok::<_, Box<dyn Error>>(Trial::Rejected);
        };
        let repaired = harness.capture(candidate, Worker::Repaired, None)?;
        let repaired_bytes = serde_json::to_vec(&repaired)?;
        match harness
            .check(&repaired_bytes, candidate, Worker::Repaired, LIMIT)?
            .result
        {
            RecordingOutcome::Matched { .. } => {}
            RecordingOutcome::Mismatch { .. } => return Ok(Trial::Rejected),
            RecordingOutcome::Unresolved { reason, .. } => return Ok(Trial::Unresolved(reason)),
        }
        let bytes = serde_json::to_vec_pretty(&capture)?;
        let report = harness.check(&bytes, candidate, Worker::Volatile, LIMIT)?;
        let other = if candidate.contains(&Command::Deliver(Identity::Second)) {
            "Once"
        } else {
            "Never"
        };
        if duplicate_failure(&report, candidate.len(), other) {
            Ok(Trial::SameFailure(bytes))
        } else if let RecordingOutcome::Unresolved { reason, .. } = report.result {
            Ok(Trial::Unresolved(reason))
        } else {
            Ok(Trial::Rejected)
        }
    })?;
    assert_eq!(reduction.stop, deletions::Stop::NoFurtherDeletion);
    let (commands, minimized_bytes) = reduction.reduced.expect("second request can be removed");
    assert_eq!(commands, minimized);
    assert_eq!(commands.len(), 5);
    let minimized_report = harness.check(&minimized_bytes, &minimized, Worker::Volatile, LIMIT)?;
    assert!(
        duplicate_failure(&minimized_report, 5, "Never"),
        "{minimized_report:?}"
    );

    let repaired = harness.capture(&minimized, Worker::Repaired, None)?;
    // The tutorial asks what an observer can infer without seeing markers.
    let faulty = decode_recording(&minimized_bytes)?;
    for (run, durable, last) in [(&faulty, false, 2), (&repaired, true, 1)] {
        let mut inbox = Inbox::new(durable);
        assert_eq!(run.steps.len(), 5);
        for (i, count) in [0, 1, 1, 1, last].into_iter().enumerate() {
            assert_eq!(minimized[i].execute(&mut inbox)?, "accepted");
            assert_eq!(inbox.effect_log(), vec![Request::First; count]);
            let step = &run.steps[i];
            assert_eq!(step.reply.as_deref(), Some("accepted"));
            let label = ["Never", "Once", "Repeated"][count];
            assert_eq!(step.destination, Some(applications(label, "Never")));
        }
    }
    let repaired_bytes = serde_json::to_vec_pretty(&repaired)?;
    let repaired_report = harness.check(&repaired_bytes, &minimized, Worker::Repaired, LIMIT)?;
    require_match(&repaired_report, 5);
    assert_eq!(
        repaired.steps.last().unwrap().destination,
        Some(applications("Once", "Never"))
    );

    let repaired_original = harness.capture(&original, Worker::Repaired, None)?;
    let repaired_original_bytes = serde_json::to_vec_pretty(&repaired_original)?;
    let repaired_original_report =
        harness.check(&repaired_original_bytes, &original, Worker::Repaired, LIMIT)?;
    require_match(&repaired_original_report, original.len());

    if let Some(directory) = std::env::var_os("INBOX_CONFORMANCE_EVIDENCE") {
        let directory = Path::new(&directory);
        save_new(&directory.join("mapping.json"), MAPPING)?;
        for (name, schedule, worker, bytes, report) in [
            (
                "original",
                &original,
                Worker::Volatile,
                &original_bytes,
                &original_report,
            ),
            (
                "minimized",
                &minimized,
                Worker::Volatile,
                &minimized_bytes,
                &minimized_report,
            ),
            (
                "repaired",
                &minimized,
                Worker::Repaired,
                &repaired_bytes,
                &repaired_report,
            ),
            (
                "repaired-original",
                &original,
                Worker::Repaired,
                &repaired_original_bytes,
                &repaired_original_report,
            ),
        ] {
            retain_and_recheck(&harness, directory, name, schedule, worker, bytes, report)?;
        }
    }
    Ok(())
}

#[test]
fn interrupted_missing_and_out_of_work_runs_remain_unresolved() -> TestResult {
    let harness = Harness::prepare()?;
    let schedule: Vec<Command> = serde_json::from_str(MINIMIZED)?;
    let prefix = harness.capture(&schedule, Worker::Repaired, Some(4))?;
    let bytes = serde_json::to_vec(&prefix)?;
    assert!(matches!(
        harness
            .check(&bytes, &schedule, Worker::Repaired, LIMIT)?
            .result,
        RecordingOutcome::Unresolved {
            step: 5,
            reason: RecordingStop::Interrupted
        }
    ));

    let mut complete = harness.capture(&schedule, Worker::Repaired, None)?;
    let bytes = serde_json::to_vec(&complete)?;
    assert!(matches!(
        harness
            .check(&bytes, &schedule, Worker::Repaired, 0)?
            .result,
        RecordingOutcome::Unresolved {
            reason: RecordingStop::Budget,
            ..
        }
    ));
    let work = harness
        .check(&bytes, &schedule, Worker::Repaired, LIMIT)?
        .work
        .0;
    require_match(
        &harness.check(&bytes, &schedule, Worker::Repaired, work)?,
        schedule.len(),
    );
    assert!(matches!(
        harness
            .check(&bytes, &schedule, Worker::Repaired, work - 1)?
            .result,
        RecordingOutcome::Unresolved {
            reason: RecordingStop::Budget,
            ..
        }
    ));
    complete.steps[4].destination = None;
    let bytes = serde_json::to_vec(&complete)?;
    assert!(matches!(
        harness
            .check(&bytes, &schedule, Worker::Repaired, LIMIT)?
            .result,
        RecordingOutcome::Unresolved {
            step: 5,
            reason: RecordingStop::MissingObservation
        }
    ));

    complete.steps.pop();
    let truncated = serde_json::to_vec(&complete)?;
    assert!(
        harness
            .check(&truncated, &schedule, Worker::Repaired, LIMIT)
            .is_err()
    );
    assert!(
        harness
            .check(&bytes, &schedule, Worker::Volatile, LIMIT)
            .is_err()
    );
    Ok(())
}

#[test]
fn same_process_retry_and_new_post_restart_work_are_legal() -> TestResult {
    use Command::{Crash, Deliver, Restart, Submit};
    use Identity::{First, Second};

    let harness = Harness::prepare()?;
    let schedule = [
        Submit(First),
        Deliver(First),
        Deliver(First),
        Crash,
        Restart,
        Submit(Second),
        Deliver(Second),
    ];
    let capture = harness.capture(&schedule, Worker::Volatile, None)?;
    let report = harness.check(
        &serde_json::to_vec(&capture)?,
        &schedule,
        Worker::Volatile,
        LIMIT,
    )?;
    require_match(&report, schedule.len());
    assert_eq!(
        capture.steps.last().unwrap().destination,
        Some(applications("Once", "Once"))
    );
    Ok(())
}

#[test]
fn lesson_captures_match_both_workers() -> TestResult {
    let harness = Harness::prepare()?;
    let commands: Vec<Command> = serde_json::from_str(MINIMIZED)?;
    for worker in [Worker::Volatile, Worker::Repaired] {
        let capture = harness.capture(&commands, worker, None)?;
        let published = match worker {
            Worker::Volatile => include_str!("../regressions/rust-inbox-volatile-v1.json"),
            Worker::Repaired => include_str!("../regressions/rust-inbox-repaired-v1.json"),
        };
        assert_eq!(serde_json::to_string(&capture)?, published.trim_end());
        let report = harness.check(published.as_bytes(), &commands, worker, LIMIT)?;
        match worker {
            Worker::Volatile => assert!(duplicate_failure(&report, 5, "Never")),
            Worker::Repaired => require_match(&report, 5),
        }
    }
    Ok(())
}
