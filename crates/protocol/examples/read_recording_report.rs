//! Summarize saved recording check reports without linking the model checker.

use std::{env, error::Error, fs::File, io::Read, path::Path};

use model_workbench_protocol::recording::{
    RECORDING_CHECK_BYTE_LIMIT, RecordingOutcome, RecordingStop, decode_recording_check,
};

fn read_report(path: &Path) -> Result<(), Box<dyn Error>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(RECORDING_CHECK_BYTE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    let report = decode_recording_check(&bytes)?;
    let outcome = match report.result {
        RecordingOutcome::Matched { steps, .. } => format!("matched {steps} commands"),
        RecordingOutcome::Mismatch { step: 0, .. } => "initial mismatch".into(),
        RecordingOutcome::Mismatch { step, .. } => format!("mismatch at command {step}"),
        RecordingOutcome::Unresolved { step, reason } => {
            let reason = match reason {
                RecordingStop::Budget => "verification limit reached",
                RecordingStop::MissingObservation => "missing observation",
                RecordingStop::Interrupted => "capture interrupted",
            };
            format!("unresolved at position {step} ({reason})")
        }
    };
    println!("{} / {}: {outcome}", report.scenario, report.property);
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut paths = env::args_os().skip(1).peekable();
    if paths.peek().is_none() {
        return Err("usage: read_recording_report REPORT.json [REPORT.json ...]".into());
    }
    for path in paths {
        read_report(Path::new(&path))
            .map_err(|error| format!("{}: {error}", Path::new(&path).display()))?;
    }
    Ok(())
}
