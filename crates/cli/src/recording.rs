use std::{ffi::OsString, io::Write, path::PathBuf};

use model_workbench::{
    ComparedObservation, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, ObservationCandidate,
    RecordingOutcome, RecordingStop, Witness, check_operation_recording, check_recording,
    operations::OperationRecordingOutcome,
};
use model_workbench_protocol::recording::{RecordedCommand, decode_recording};

use crate::{args, files, output_error, render};

pub(crate) struct Request {
    model: PathBuf,
    mapping: PathBuf,
    operation_mapping: bool,
    recording: PathBuf,
    scenario: String,
    work_limit: u64,
    json: bool,
    explain_path: bool,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut mapping, mut recording, mut scenario, mut work_limit) = (None, None, None, None);
    let mut json = false;
    let mut explain_path = false;
    let mut operation_mapping = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--mapping") if mapping.is_none() => {
                mapping = Some(args::required(&mut args, "--mapping")?.into());
            }
            Some("--operation-mapping") if mapping.is_none() => {
                mapping = Some(args::required(&mut args, "--operation-mapping")?.into());
                operation_mapping = true;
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
            Some("--explain-path") if !explain_path => explain_path = true,
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated recording option {flag:?}"
                )));
            }
        }
    }
    if explain_path && (!operation_mapping || json) {
        return Err(args::input(
            "--explain-path requires --operation-mapping and text output",
        ));
    }
    Ok(Request {
        model,
        mapping: mapping.ok_or_else(|| args::input("missing --mapping or --operation-mapping"))?,
        operation_mapping,
        recording: recording.ok_or_else(|| args::input("missing --recording"))?,
        scenario: scenario.ok_or_else(|| args::input("missing --scenario"))?,
        work_limit: work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        json,
        explain_path,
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
    if request.operation_mapping {
        let report = check_operation_recording(
            &document,
            &request.scenario,
            &mapping,
            &recording,
            request.work_limit,
        )?;
        let result = match &report.result {
            OperationRecordingOutcome::Matched { command_ends, path } => View::Matched {
                commands: command_ends.len(),
                modeled_steps: Some(path.steps.len()),
            },
            OperationRecordingOutcome::Mismatch {
                step,
                observed,
                expected_examples,
            } => View::Mismatch(*step, observed, expected_examples),
            OperationRecordingOutcome::Unresolved { step, reason } => {
                View::Unresolved(*step, *reason)
            }
        };
        let status = write_report(out, request.json, &report, &report.scenario, result)?;
        if request.explain_path
            && let OperationRecordingOutcome::Matched { command_ends, path } = &report.result
        {
            let capture =
                decode_recording(&recording).map_err(|error| args::input(error.to_string()))?;
            write_operation_path(out, &capture.steps, path, command_ends)?;
        }
        return Ok(status);
    }
    let report = check_recording(
        &document,
        &request.scenario,
        &mapping,
        &recording,
        request.work_limit,
    )?;
    let result = match &report.result {
        RecordingOutcome::Matched { steps, .. } => View::Matched {
            commands: *steps,
            modeled_steps: None,
        },
        RecordingOutcome::Mismatch {
            step,
            observed,
            expected_examples,
        } => View::Mismatch(*step, observed, expected_examples),
        RecordingOutcome::Unresolved { step, reason } => View::Unresolved(*step, *reason),
    };
    write_report(out, request.json, &report, &report.scenario, result)
}

fn write_operation_path(
    out: &mut impl Write,
    commands: &[RecordedCommand],
    path: &Witness,
    command_ends: &[usize],
) -> Result<(), Diagnostic> {
    if commands.len() != command_ends.len() {
        return Err(args::input(
            "matched path differs from the recording command count",
        ));
    }
    let mut start = 0;
    for (index, (command, &end)) in commands.iter().zip(command_ends).enumerate() {
        let arguments = render::bindings(command.arguments.iter());
        let reply = command
            .reply
            .as_deref()
            .ok_or_else(|| args::input("matched recording command has no observed reply"))?;
        writeln!(
            out,
            "  Command {} {:?}({}) replied {reply:?}",
            index + 1,
            command.command,
            arguments.escape_debug(),
        )
        .map_err(output_error)?;
        for (offset, step) in path.steps[start..end].iter().enumerate() {
            let arguments = render::bindings(step.arguments.iter());
            writeln!(
                out,
                "    {}. {}({arguments})",
                start + offset + 1,
                step.action
            )
            .map_err(output_error)?;
        }
        start = end;
    }
    Ok(())
}

enum View<'a> {
    Matched {
        commands: usize,
        modeled_steps: Option<usize>,
    },
    Mismatch(usize, &'a ComparedObservation, &'a [ObservationCandidate]),
    Unresolved(usize, RecordingStop),
}

fn write_report(
    out: &mut impl Write,
    json: bool,
    report: &impl serde::Serialize,
    scenario: &str,
    result: View<'_>,
) -> Result<u8, Diagnostic> {
    if json {
        serde_json::to_writer(&mut *out, report).map_err(|error| {
            args::input(format!("could not write the recording report: {error}"))
        })?;
        writeln!(out).map_err(output_error)?;
    } else {
        match result {
            View::Matched {
                commands,
                modeled_steps,
            } => {
                writeln!(
                    out,
                    "Recording matched after {commands} commands in {scenario}."
                )
                .map_err(output_error)?;
                if let Some(steps) = modeled_steps {
                    writeln!(out, "  The modeled path contains {steps} steps.")
                        .map_err(output_error)?;
                }
            }
            View::Mismatch(step, observed, expected_examples) => {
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
            View::Unresolved(step, reason) => {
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
    Ok(match result {
        View::Matched { .. } => 0,
        View::Mismatch(..) => 1,
        View::Unresolved(..) => 3,
    })
}
