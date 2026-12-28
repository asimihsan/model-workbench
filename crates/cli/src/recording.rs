use std::{ffi::OsString, io::Write, path::PathBuf};

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, RecordingOutcome, check_recording,
};

use crate::{args, files, output_error};

pub(crate) struct Request {
    model: PathBuf,
    mapping: PathBuf,
    recording: PathBuf,
    scenario: String,
    work_limit: u64,
    json: bool,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut mapping, mut recording, mut scenario, mut work_limit) = (None, None, None, None);
    let mut json = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--mapping") if mapping.is_none() => {
                mapping = Some(args::required(&mut args, "--mapping")?.into());
            }
            Some("--recording") if recording.is_none() => {
                recording = Some(args::required(&mut args, "--recording")?.into());
            }
            Some("--scenario") if scenario.is_none() => {
                scenario = Some(args::text(&mut args, "--scenario")?);
            }
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    args::text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| args::input("--work-limit requires an unsigned integer"))?,
                );
            }
            Some("--json") if !json => json = true,
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated recording option {flag:?}"
                )));
            }
        }
    }
    Ok(Request {
        model,
        mapping: mapping.ok_or_else(|| args::input("missing --mapping"))?,
        recording: recording.ok_or_else(|| args::input("missing --recording"))?,
        scenario: scenario.ok_or_else(|| args::input("missing --scenario"))?,
        work_limit: work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        json,
    })
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    let mapping = files::read(
        &request.mapping,
        model_workbench::OBSERVATION_MAPPING_BYTE_LIMIT,
        DiagnosticKind::Input,
    )?;
    let recording = files::read(
        &request.recording,
        model_workbench::RECORDING_BYTE_LIMIT,
        DiagnosticKind::Input,
    )?;
    let report = check_recording(
        &document,
        &request.scenario,
        &mapping,
        &recording,
        request.work_limit,
    )?;
    if request.json {
        serde_json::to_writer(&mut *out, &report).map_err(|error| {
            args::input(format!("could not write the recording report: {error}"))
        })?;
        writeln!(out).map_err(output_error)?;
    } else {
        match &report.result {
            RecordingOutcome::Matched { steps, .. } => {
                writeln!(
                    out,
                    "Recording matched after {steps} commands in {}.",
                    report.scenario
                )
                .map_err(output_error)?;
            }
            RecordingOutcome::Mismatch {
                step,
                observed,
                expected_examples,
            } => {
                let command = observed.command.as_deref().unwrap_or("initial observation");
                writeln!(out, "Recording mismatch at step {step} ({command}).")
                    .map_err(output_error)?;
                if let Some(reply) = &observed.reply {
                    writeln!(out, "  Observed reply {reply}").map_err(output_error)?;
                }
                for field in &observed.fields {
                    writeln!(out, "  Observed {} = {}", field.name, field.value)
                        .map_err(output_error)?;
                }
                if expected_examples.is_empty() {
                    writeln!(out, "  No permitted candidate reached this observation.")
                        .map_err(output_error)?;
                }
                for example in expected_examples {
                    let action = example.action.as_deref().unwrap_or("initial state");
                    writeln!(out, "  Possible {action}").map_err(output_error)?;
                    if let Some(reply) = &example.reply {
                        writeln!(out, "    Reply {reply}").map_err(output_error)?;
                    }
                    for field in &example.fields {
                        writeln!(out, "    {} = {}", field.name, field.value)
                            .map_err(output_error)?;
                    }
                }
            }
            RecordingOutcome::Unresolved { step, reason } => {
                use model_workbench::RecordingStop;
                let reason = match reason {
                    RecordingStop::Budget => "verification limit reached",
                    RecordingStop::MissingObservation => "missing required observation",
                    RecordingStop::Interrupted => "capture interrupted",
                };
                writeln!(out, "Recording unresolved at step {step} ({reason}).")
                    .map_err(output_error)?;
            }
        }
    }
    Ok(match report.result {
        RecordingOutcome::Matched { .. } => 0,
        RecordingOutcome::Mismatch { .. } => 1,
        RecordingOutcome::Unresolved { .. } => 3,
    })
}

#[cfg(test)]
mod schema {
    use model_workbench::{ExternalRecording, ObservationMapping, RecordingCheck};
    use schemars::{JsonSchema, SchemaGenerator, generate::SchemaSettings};

    fn export<T: JsonSchema>() {
        let Some(path) = std::env::var_os("MODEL_WORKBENCH_SCHEMA_OUT") else {
            return;
        };
        let generator: SchemaGenerator = SchemaSettings::draft2020_12().into_generator();
        let schema = generator.into_root_schema_for::<T>();
        let bytes = serde_json::to_vec_pretty(&schema).unwrap();
        crate::files::publish(std::path::Path::new(&path), &bytes).unwrap();
    }

    #[test]
    #[ignore = "schema export via Mise"]
    fn write_recording_schema() {
        export::<ExternalRecording>();
    }

    #[test]
    #[ignore = "schema export via Mise"]
    fn write_mapping_schema() {
        export::<ObservationMapping>();
    }

    #[test]
    #[ignore = "schema export via Mise"]
    fn write_recording_report_schema() {
        export::<RecordingCheck>();
    }
}
