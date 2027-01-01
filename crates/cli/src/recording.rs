use std::{io::Write, path::PathBuf};

use clap::{ArgGroup, Parser};

use model_workbench::{
    ComparedObservation, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, ObservationCandidate,
    RecordingOutcome, RecordingStop, Witness, check_operation_recording, check_recording,
    operations::OperationRecordingOutcome,
};
use model_workbench_protocol::recording::{RecordedCommand, decode_recording};

use crate::{args, files, output_error, render};

pub(crate) struct Request {
    model: PathBuf,
    mapping: Mapping,
    recording: PathBuf,
    scenario: String,
    work_limit: u64,
    json: bool,
    explain_path: bool,
}

enum Mapping {
    Observation(PathBuf),
    Operation(PathBuf),
}

impl Mapping {
    fn path(&self) -> &std::path::Path {
        match self {
            Self::Observation(path) | Self::Operation(path) => path,
        }
    }
}

#[derive(Parser)]
#[command(
    name = "check-recording",
    bin_name = "model-workbench check-recording",
    about = "Check a recording against a model",
    group(ArgGroup::new("mapping_kind").required(true).args(["mapping", "operation_mapping"])),
    after_long_help = concat!(
        "A matched report verifies the observed recording. Unresolved leaves the comparison open.\n\n",
        "Examples:\n  model-workbench check-recording \\\n",
        "    examples/durable-inbox/durable_inbox.model --scenario Safe \\\n",
        "    --mapping examples/durable-inbox/recordings/mapping.json \\\n",
        "    --recording examples/durable-inbox/recordings/atomic.recording.json"
    )
)]
pub(crate) struct Arguments {
    /// Model file identified by the saved recording.
    #[arg(value_name = "MODEL")]
    model: PathBuf,
    /// Mapping for a step-by-step observation recording.
    #[arg(long, value_name = "FILE")]
    mapping: Option<PathBuf>,
    /// Mapping for commands that can span several model steps.
    #[arg(long, value_name = "FILE")]
    operation_mapping: Option<PathBuf>,
    /// Saved recording as exact JSON text.
    #[arg(long, value_name = "FILE")]
    recording: PathBuf,
    /// Declared scenario that the recording must match.
    #[arg(long, value_name = "NAME")]
    scenario: String,
    /// Total work available for matching the recording.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_WORK_LIMIT)]
    work_limit: u64,
    /// Print the recording report as JSON.
    #[arg(long)]
    json: bool,
    /// Print the grounded path for an operation mapping.
    #[arg(
        long,
        requires = "operation_mapping",
        conflicts_with_all = ["mapping", "json"]
    )]
    explain_path: bool,
}

impl TryFrom<Arguments> for Request {
    type Error = Diagnostic;

    fn try_from(arguments: Arguments) -> Result<Self, Diagnostic> {
        let mapping = match (arguments.mapping, arguments.operation_mapping) {
            (Some(path), None) => Mapping::Observation(path),
            (None, Some(path)) => Mapping::Operation(path),
            _ => return Err(args::input("choose exactly one mapping for the recording")),
        };
        Ok(Self {
            model: arguments.model,
            mapping,
            recording: arguments.recording,
            scenario: arguments.scenario,
            work_limit: arguments.work_limit,
            json: arguments.json,
            explain_path: arguments.explain_path,
        })
    }
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    let mapping = files::read(
        request.mapping.path(),
        model_workbench::OBSERVATION_MAPPING_BYTE_LIMIT,
        DiagnosticKind::Input,
    )?;
    let recording = files::read(
        &request.recording,
        model_workbench::RECORDING_BYTE_LIMIT,
        DiagnosticKind::Input,
    )?;
    if matches!(request.mapping, Mapping::Operation(_)) {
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

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &[&str] = &[
        "check-recording",
        "model file",
        "--scenario",
        "Safe",
        "--recording",
        "recording file",
    ];

    #[test]
    fn extracts_a_single_mapping_and_the_correct_output_settings() {
        let observation: Request = Arguments::try_parse_from(
            [BASE, &["--mapping", "observation file", "--json"]].concat(),
        )
        .unwrap()
        .try_into()
        .unwrap();
        assert!(matches!(&observation.mapping, Mapping::Observation(_)));
        assert_eq!(
            observation.mapping.path(),
            PathBuf::from("observation file")
        );
        assert!(observation.json);
        assert!(!observation.explain_path);
        assert_eq!(observation.work_limit, DEFAULT_WORK_LIMIT);

        let operation: Request = Arguments::try_parse_from(
            [
                BASE,
                &[
                    "--operation-mapping",
                    "operation file",
                    "--explain-path",
                    "--work-limit",
                    "0",
                ],
            ]
            .concat(),
        )
        .unwrap()
        .try_into()
        .unwrap();
        assert!(matches!(&operation.mapping, Mapping::Operation(_)));
        assert!(operation.explain_path);
        assert!(!operation.json);
        assert_eq!(operation.work_limit, 0);
    }

    #[test]
    fn rejects_missing_or_conflicting_mappings_and_output_modes() {
        for options in [
            &[][..],
            &[
                "--mapping",
                "observation",
                "--operation-mapping",
                "operation",
            ],
            &["--mapping", "observation", "--explain-path"],
            &[
                "--operation-mapping",
                "operation",
                "--json",
                "--explain-path",
            ],
        ] {
            assert!(
                Arguments::try_parse_from([BASE, options].concat()).is_err(),
                "{options:?}"
            );
        }
    }
}
