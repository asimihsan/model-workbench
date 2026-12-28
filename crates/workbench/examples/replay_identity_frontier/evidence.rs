//! Read the existing independent SQLite recording without trusting its finding.
use std::error::Error;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use model_workbench::{Binding, DEFAULT_WORK_LIMIT, Value, prepare, replay};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const MAX_FILE_BYTES: u64 = 256 * 1024;
pub(crate) const MAX_STEPS: usize = 32;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Envelope {
    pub schema: String,
    pub model_case_sha256: String,
    pub observation_fields: Vec<String>,
    pub recording: Recording,
    pub finding: Finding,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Finding {
    pub outcome: String,
    pub position: usize,
    pub field: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Identity {
    pub revision: String,
    pub source_sha256: String,
    pub scenario: String,
    pub property_name: String,
    pub trace_sha256: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Recording {
    pub identity: Identity,
    pub initial: Option<Durable>,
    pub initial_pid: Option<u32>,
    pub steps: Vec<Sample>,
    pub end: Option<Vec<Token>>,
    pub interruption: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sample {
    pub command: Vec<Token>,
    pub reply: Option<Vec<Token>>,
    pub durable: Option<Durable>,
    pub pid: Option<u32>,
    pub exitcode: Option<i32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Durable {
    pub generation: Option<String>,
    pub cursor: Option<String>,
    pub reset: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Token {
    Word(String),
    Number(u8),
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

fn read(path: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("Replay Identity evidence exceeds the file limit".into());
    }
    Ok(bytes)
}

#[derive(Deserialize)]
struct Case {
    schema: String,
    engine: Engine,
    source_sha256: String,
    cases: Vec<CaseRow>,
}

#[derive(Deserialize)]
struct Engine {
    revision: String,
}

#[derive(Deserialize)]
struct CaseRow {
    scenario: String,
    property: String,
    verdict: String,
    trace_file: String,
    trace: TraceFile,
}

#[derive(Deserialize)]
struct TraceFile {
    status: String,
    sha256: String,
}

pub(crate) fn load(
    directory: &Path,
    revision: &str,
    source: &str,
) -> Result<(Envelope, String), Box<dyn Error>> {
    let recording = read(&directory.join("recording.json"))?;
    let envelope: Envelope = serde_json::from_slice(&recording)?;
    let identity = &envelope.recording.identity;
    if envelope.schema != "model-workbench/replay-identity-recording/v1"
        || envelope.observation_fields != ["generation", "cursor", "reset"]
        || revision.len() != 40
        || !revision
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        || identity.revision != revision
        || identity.scenario != "Bound"
        || identity.property_name != "DeliveredAfterStale"
        || identity.source_sha256 != digest(source.as_bytes())
        || read(&directory.join("replay_identity.model"))? != source.as_bytes()
    {
        return Err("Replay Identity evidence source, checkout, origin or receipt differs".into());
    }
    if envelope.recording.steps.len() > MAX_STEPS {
        return Err("Replay Identity recording exceeds the step limit".into());
    }
    let case = read(&directory.join("case.json"))?;
    let trace = read(&directory.join("bound.trace.json"))?;
    verify_origin(&envelope, source, &case, &trace)?;
    let swapped_trace = read(&directory.join("unbound.trace.json"))?;
    let mut forged = envelope.clone();
    forged.recording.identity.trace_sha256 = digest(&swapped_trace);
    if verify_origin(&forged, source, &case, &swapped_trace).is_ok() {
        return Err("mismatched original trace passed provenance checks".into());
    }
    Ok((envelope, digest(&recording)))
}

fn verify_origin(
    envelope: &Envelope,
    source: &str,
    case_bytes: &[u8],
    trace: &[u8],
) -> Result<(), Box<dyn Error>> {
    let identity = &envelope.recording.identity;
    let case: Case = serde_json::from_slice(case_bytes)?;
    let mut origins = case.cases.iter().filter(|row| row.scenario == "Bound");
    let origin = origins
        .next()
        .ok_or("missing Bound origin in the model case")?;
    if origins.next().is_some()
        || case.schema != "model-workbench/replay-identity-case/v1"
        || case.engine.revision != identity.revision
        || case.source_sha256 != identity.source_sha256
        || digest(case_bytes) != envelope.model_case_sha256
        || origin.property != identity.property_name
        || origin.verdict != "found"
        || origin.trace_file != "bound.trace.json"
        || origin.trace.status != "saved"
        || origin.trace.sha256 != identity.trace_sha256
        || digest(trace) != identity.trace_sha256
    {
        return Err("recording and retained model case disagree about trace origin".into());
    }
    let document = prepare(source)?;
    let checked = replay(&document, trace, Some(DEFAULT_WORK_LIMIT))?;
    if checked.selection.scenario != identity.scenario
        || checked.selection.property != identity.property_name
        || checked.instance.bindings
            != [Binding::new(
                "policy",
                Value::atom("Policy", "MatchGeneration"),
            )]
    {
        return Err("strictly replayed trace disagrees with claimed recording origin".into());
    }
    Ok(())
}
