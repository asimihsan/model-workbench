//! Drive an isolated SQLite capture and check its recordings through the Rust API.
// SPDX-License-Identifier: MPL-2.0

use std::{
    error::Error,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use model_workbench::{
    DEFAULT_WORK_LIMIT, OBSERVATION_MAPPING_BYTE_LIMIT, RECORDING_BYTE_LIMIT, RecordingOutcome,
    RecordingStop, check_recording, prepare,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[path = "process_conformance/replay_controls.rs"]
mod replay_controls;

// Case name, scenario, outcome and matched length or first disagreement.
const INBOX_CASES: [(&str, &str, &str, usize); 7] = [
    ("split_schedule", "Split", "matched", 5),
    ("same_split_recording_against_atomic", "Safe", "mismatch", 2),
    ("atomic", "Safe", "matched", 7),
    ("commit_before_crash", "Split", "matched", 10),
    ("second_request_first", "Safe", "matched", 7),
    ("volatile_after_restart", "Safe", "mismatch", 2),
    ("observation_timeout", "Safe", "unresolved", 2),
];

const REPLAY_IDENTITY_CASES: [(&str, &str, &str, usize); 2] = [
    ("bound", "Bound", "matched", 11),
    ("unbound_contrast", "Unbound", "mismatch", 8),
];

struct Capture {
    kind: &'static str,
    property: &'static str,
    cases: &'static [(&'static str, &'static str, &'static str, usize)],
    model: PathBuf,
    recording: PathBuf,
    exports: PathBuf,
    receipt: PathBuf,
}

#[derive(Debug)]
struct InterruptedAdapter(String);

impl std::fmt::Display for InterruptedAdapter {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "process conformance unresolved in {}", self.0)
    }
}

impl Error for InterruptedAdapter {}

#[derive(Deserialize)]
struct ExportManifest {
    status: String,
    kind: String,
    revision: String,
    engine: EngineIdentity,
    capture_sha256: String,
    source_sha256: String,
    mapping_sha256: String,
    cases: Vec<ExportCase>,
}

#[derive(Deserialize)]
struct EngineIdentity {
    revision: String,
}

#[derive(Deserialize)]
struct ExportCase {
    name: String,
    scenario: String,
    property: String,
    sha256: String,
    report_sha256: String,
    expected_outcome: String,
    expected_position: usize,
}

#[derive(Serialize)]
struct CheckedCase {
    name: String,
    outcome: &'static str,
    position: usize,
    report_sha256: String,
}

fn read(path: &Path, limit: usize) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut data = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(format!(
            "conformance input exceeds its byte limit: {}",
            path.display()
        )
        .into());
    }
    Ok(data)
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

fn run_python(script: &str, arguments: &[&str], stdout: Stdio) -> Result<(), Box<dyn Error>> {
    let mut command = Command::new("python");
    command
        .args(["-B", "scripts/run_conformance_process.py", "120", script])
        .args(arguments);
    run_process(command, script, stdout)
}

fn run_process(mut command: Command, name: &str, stdout: Stdio) -> Result<(), Box<dyn Error>> {
    let status = command
        .env_remove("GITHUB_TOKEN")
        .env_remove("FORGEJO_TOKEN")
        .env_remove("GITEA_TOKEN")
        .env_remove("CARGO_GIT_READ_TOKEN")
        .stdin(Stdio::null())
        .stdout(stdout)
        .status()?;
    match status.code() {
        Some(0) => Ok(()),
        Some(3) => Err(InterruptedAdapter(name.into()).into()),
        _ => Err(format!("process conformance adapter failed in {name}: {status}").into()),
    }
}

fn verify_exports(capture: &Capture, revision: &str) -> Result<Vec<CheckedCase>, Box<dyn Error>> {
    let directory = &capture.exports;
    let manifest: ExportManifest = serde_json::from_slice(&read(
        &directory.join("manifest.json"),
        RECORDING_BYTE_LIMIT,
    )?)?;
    let source = read(&capture.model, model_workbench::SOURCE_BYTE_LIMIT)?;
    let mapping = read(
        &directory.join("mapping.json"),
        OBSERVATION_MAPPING_BYTE_LIMIT,
    )?;
    let raw = read(&capture.recording, 1024 * 1024)?;
    if manifest.status != "verified"
        || manifest.kind != capture.kind
        || manifest.revision != revision
        || manifest.engine.revision != revision
        || manifest.capture_sha256 != digest(&raw)
        || manifest.source_sha256 != digest(&source)
        || manifest.mapping_sha256 != digest(&mapping)
        || !manifest
            .cases
            .iter()
            .map(|case| {
                (
                    case.name.as_str(),
                    case.scenario.as_str(),
                    case.expected_outcome.as_str(),
                    case.expected_position,
                )
            })
            .eq(capture.cases.iter().copied())
    {
        return Err("process conformance export identity differs from the capture".into());
    }
    let document = prepare(std::str::from_utf8(&source)?)?;
    let mut results = Vec::with_capacity(manifest.cases.len());
    for case in manifest.cases {
        let recording = read(
            &directory.join(format!("{}.recording.json", case.name)),
            RECORDING_BYTE_LIMIT,
        )?;
        let saved = read(
            &directory.join(format!("{}.check.json", case.name)),
            1024 * 1024,
        )?;
        if case.sha256 != digest(&recording) || case.report_sha256 != digest(&saved) {
            return Err("process conformance recording or report changed".into());
        }
        let result = check_recording(
            &document,
            &case.scenario,
            &mapping,
            &recording,
            DEFAULT_WORK_LIMIT,
        )?;
        let (outcome, position) = match &result.result {
            RecordingOutcome::Matched { steps, .. } => ("matched", *steps),
            RecordingOutcome::Mismatch { step, .. } => ("mismatch", *step),
            RecordingOutcome::Unresolved {
                step,
                reason: RecordingStop::Interrupted,
            } => ("unresolved", *step),
            RecordingOutcome::Unresolved { .. } => {
                return Err(
                    format!("process conformance verification stopped in {}", case.name).into(),
                );
            }
        };
        if case.property != capture.property
            || result.property != capture.property
            || result.implementation_revision != revision
            || (outcome, position) != (case.expected_outcome.as_str(), case.expected_position)
            || serde_json::to_value(&result)?
                != serde_json::from_slice::<serde_json::Value>(&saved)?
        {
            return Err(format!("Rust, CLI and process evidence disagree in {}", case.name).into());
        }
        if capture.kind == "replay-identity" && case.name == "unbound_contrast" {
            replay_controls::verify(&document, &mapping, &recording, directory)?;
        }
        results.push(CheckedCase {
            name: case.name,
            outcome,
            position,
            report_sha256: case.report_sha256,
        });
    }
    Ok(results)
}

fn capture_inbox(output: &Path, revision: &str) -> Result<Capture, Box<dyn Error>> {
    let recording = output.join("inbox-sqlite-recordings.json");
    run_python(
        "examples/durable-inbox/conformance/recording_cases.py",
        &["--revision", revision],
        Stdio::from(File::create_new(&recording)?),
    )?;
    Ok(Capture {
        kind: "inbox",
        property: "AtMostOnce",
        cases: &INBOX_CASES,
        model: "examples/durable-inbox/durable_inbox.model".into(),
        recording,
        exports: output.join("inbox-recording-exports"),
        receipt: output.join("inbox-process-conformance.json"),
    })
}

fn capture_replay_identity(
    output: &Path,
    revision: &str,
    cli: &str,
    frontier: &str,
) -> Result<Capture, Box<dyn Error>> {
    run_python(
        "examples/replay-identity/conformance/run.py",
        &[
            "--revision",
            revision,
            "--workbench",
            cli,
            "--output",
            path_arg(output)?,
        ],
        Stdio::inherit(),
    )?;
    let mut command = Command::new(frontier);
    command.arg(output).arg(revision);
    run_process(
        command,
        "Replay Identity frontier controls",
        Stdio::from(File::create_new(output.join("frontier.json"))?),
    )?;
    Ok(Capture {
        kind: "replay-identity",
        property: "CursorWithinReplay",
        cases: &REPLAY_IDENTITY_CASES,
        model: output.join("replay_identity.model"),
        recording: output.join("recording.json"),
        exports: output.join("recording-exports"),
        receipt: output.join("process-conformance.json"),
    })
}

fn path_arg(path: &Path) -> Result<&str, Box<dyn Error>> {
    path.to_str().ok_or("conformance path must be UTF-8".into())
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(kind), Some(revision), Some(cli), Some(output)) =
        (args.next(), args.next(), args.next(), args.next())
    else {
        return Err(
            "usage: process_conformance KIND REVISION WORKBENCH_CLI OUTPUT [FRONTIER]".into(),
        );
    };
    if revision.len() != 40
        || !revision
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err("process conformance requires an exact lowercase engine revision".into());
    }
    let output = Path::new(&output);
    let capture = match (kind.as_str(), args.next(), args.next()) {
        ("inbox", None, None) => capture_inbox(output, &revision)?,
        ("replay-identity", Some(frontier), None) => {
            capture_replay_identity(output, &revision, &cli, &frontier)?
        }
        _ => return Err("expected inbox or replay-identity with its frontier executable".into()),
    };
    run_python(
        "scripts/export_recordings.py",
        &[
            capture.kind,
            "--revision",
            &revision,
            "--source",
            path_arg(&capture.model)?,
            "--capture",
            path_arg(&capture.recording)?,
            "--output",
            path_arg(&capture.exports)?,
            "--workbench",
            &cli,
        ],
        Stdio::null(),
    )?;
    let checked = verify_exports(&capture, &revision)?;
    let file = File::create_new(capture.receipt)?;
    serde_json::to_writer_pretty(file, &checked)?;
    println!(
        "Rust process runner verified {} {} cases",
        checked.len(),
        capture.kind
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            if error.is::<InterruptedAdapter>() {
                ExitCode::from(3)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
