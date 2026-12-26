mod args;
mod compare_runs;
mod contrast;
mod enumeration;
mod fairness;
mod files;
mod owned_check;
mod proof_replay;
mod quality;
mod render;
mod result_json;
mod scenario_compare;

use std::{
    io::{self, Write},
    process::ExitCode,
};

use model_workbench as workbench;

use crate::args::Command;

fn main() -> ExitCode {
    match args::parse(std::env::args_os().skip(1)).and_then(run) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            ExitCode::from(if error.kind == workbench::DiagnosticKind::Cutoff {
                3
            } else {
                2
            })
        }
    }
}

fn run(command: Command) -> Result<u8, workbench::Diagnostic> {
    let mut out = io::stdout().lock();
    match command {
        Command::Help => {
            writeln!(out, "{}", args::USAGE).map_err(output_error)?;
            Ok(0)
        }
        Command::ReplayProof(request) => proof_replay::run(&mut out, request),
        Command::OwnedCheck(request) => owned_check::run(&mut out, request),
        Command::Contrast(request) => contrast::run(&mut out, request),
        Command::Enumerate(request) => enumeration::run(&mut out, request),
        Command::Quality(request) => quality::run(&mut out, request),
        Command::Compare(request) => scenario_compare::run(&mut out, request),
        Command::CompareRuns { before, after } => compare_runs::run(&mut out, &before, &after),
        Command::Check {
            model,
            scenario,
            property,
            options,
            progress,
            json,
            ad_hoc,
            derived_model,
            trace,
            instance,
            instance_out,
            diagram,
        } => {
            let mut record = json.then(|| {
                result_json::Check::new(
                    &scenario,
                    &property,
                    &options,
                    progress,
                    instance.is_some(),
                )
            });
            if let Some(record) = &mut record {
                record.ad_hoc = ad_hoc;
            }
            let checked = (|| {
                let document = if ad_hoc {
                    let bytes = files::source_bytes(&model)?;
                    if let Some(record) = &mut record {
                        record.baseline_source_sha256 = Some(result_json::sha256(&bytes));
                    }
                    let source = files::source_text(&model, &bytes)?;
                    let (derived, document) =
                        workbench::prepare_ad_hoc(source, &scenario, &property)?;
                    if let Some(record) = &mut record {
                        record.source_sha256 = Some(document.source_sha256().to_owned());
                    }
                    if let Some(path) = &derived_model {
                        files::publish(path, derived.as_bytes())?;
                    }
                    document
                } else {
                    result_json::source(
                        &model,
                        record.as_mut().map(|record| &mut record.source_sha256),
                    )?
                };
                let instance = instance
                    .as_ref()
                    .map(|path| {
                        let bytes = files::instance(path)?;
                        workbench::decode_instance(&document, &bytes)
                    })
                    .transpose()?;
                if let Some(record) = &mut record {
                    record.requested_instance = instance.clone();
                }
                if progress {
                    let observed = workbench::check_with_cutoff_progress(
                        &document,
                        &scenario,
                        &property,
                        instance.as_ref(),
                        &options,
                    );
                    Ok((observed.result?, observed.progress))
                } else {
                    let report = if let Some(instance) = &instance {
                        workbench::check_instance_with_options(
                            &document, &scenario, &property, instance, &options,
                        )?
                    } else {
                        workbench::check_with_options(&document, &scenario, &property, &options)?
                    };
                    Ok((report, None))
                }
            })();
            let (report, snapshot) = match checked {
                Ok(checked) => checked,
                Err(error) => {
                    if let Some(record) = record {
                        record.write(&mut out, None, Some(&error))?;
                    }
                    return Err(error);
                }
            };
            let configuration = instance_out
                .as_ref()
                .filter(|_| report.instance.is_some())
                .map(|path| {
                    workbench::encode_instance(&report)
                        .and_then(|bytes| files::publish(path, &bytes))
                })
                .transpose();
            let publication = trace
                .as_ref()
                .filter(|_| report.witness.is_some())
                .map(|path| {
                    let bytes = workbench::encode_trace(&report)?;
                    files::publish(path, &bytes)?;
                    Ok(json.then(|| result_json::sha256(&bytes)))
                })
                .transpose();
            let drawing = diagram
                .as_ref()
                .map(|diagram| {
                    let witness = report.witness.as_ref();
                    let ending = workbench::WitnessEnding::for_outcome(report.outcome);
                    match (witness, ending) {
                        (Some(witness), Some(ending)) => draw(
                            diagram,
                            workbench::WitnessDiagramInput {
                                selection: &report.selection,
                                instance: report.instance.as_ref(),
                                ending,
                                witness,
                                lasso: report.lasso.as_ref(),
                            },
                        ),
                        _ => {
                            note(&format!(
                                "no witness, so {} was not written",
                                diagram.path.display()
                            ));
                            Ok(())
                        }
                    }
                })
                .transpose();
            if let Some(mut record) = record {
                record.trace = result_json::evidence(trace.is_some(), &publication);
                if let Ok(Some(Some(digest))) = &publication {
                    record.trace["sha256"] = serde_json::Value::String(digest.clone());
                }
                record.configuration =
                    result_json::evidence(instance_out.is_some(), &configuration);
                record.diagram = if report.witness.is_some()
                    && workbench::WitnessEnding::for_outcome(report.outcome).is_some()
                {
                    result_json::evidence(diagram.is_some(), &drawing)
                } else {
                    result_json::evidence::<()>(diagram.is_some(), &Ok(None))
                };
                let error = publication
                    .as_ref()
                    .err()
                    .or_else(|| configuration.as_ref().err())
                    .or_else(|| drawing.as_ref().err());
                record.write(&mut out, Some((&report, snapshot.as_ref())), error)?;
            } else {
                render::check(&mut out, &report).map_err(output_error)?;
                if progress && report.outcome == workbench::Outcome::Cutoff {
                    render::cutoff_progress(&mut out, snapshot.as_ref()).map_err(output_error)?;
                }
            }
            publication?;
            configuration?;
            drawing?;
            let status = Status::of(&report);
            if !json
                && let (Some(expectation), Some(judgement)) =
                    (report.expectation, report.judgement())
            {
                let judged = render::judgement(judgement);
                writeln!(
                    out,
                    "expect={} {judged}",
                    render::verdict(expectation.outcome())
                )
                .map_err(output_error)?;
            }
            if status == Status::Failed && report.expectation.is_some() {
                note_failure(&report);
            }
            Ok(status.code())
        }
        Command::CheckAll {
            model,
            options,
            trace_dir,
            json,
            verdict_words,
        } => check_all(
            &mut out,
            &model,
            &options,
            trace_dir.as_deref(),
            json,
            verdict_words,
        ),
        Command::Fairness(request) => fairness::run(&mut out, request),
        Command::Replay {
            model,
            trace,
            work_limit,
            explain_fairness,
            guard_work,
            diagram,
        } => {
            let document = files::source(&model)?;
            let bytes = files::trace(&trace)?;
            let options = workbench::ReplayOptions {
                work_limit,
                ..Default::default()
            };
            let (report, fairness, disabling_edges, guards) = if let Some(guard_work) = guard_work {
                let observed = workbench::replay_with_fairness_guards(
                    &document, &bytes, &options, guard_work,
                )?;
                (
                    observed.transitions.replay.report,
                    observed.transitions.replay.fairness,
                    observed.transitions.disabling_edges,
                    Some(observed.guards),
                )
            } else if explain_fairness {
                let observed =
                    workbench::replay_with_fairness_transitions(&document, &bytes, &options)?;
                (
                    observed.replay.report,
                    observed.replay.fairness,
                    observed.disabling_edges,
                    None,
                )
            } else {
                (
                    workbench::replay_with_options(&document, &bytes, &options)?,
                    None,
                    Vec::new(),
                    None,
                )
            };
            let drawing = diagram
                .as_ref()
                .map(|diagram| {
                    draw(
                        diagram,
                        workbench::WitnessDiagramInput {
                            selection: &report.selection,
                            instance: Some(&report.instance),
                            ending: workbench::WitnessEnding::Replayed,
                            witness: &report.witness,
                            lasso: report.lasso.as_ref(),
                        },
                    )
                })
                .transpose();
            render::replay(&mut out, &report).map_err(output_error)?;
            if explain_fairness {
                render::replay_fairness(
                    &mut out,
                    &report.witness,
                    fairness.as_ref(),
                    &disabling_edges,
                )
                .map_err(output_error)?;
            }
            if let Some(guards) = guards {
                render::replay_guards(&mut out, &guards).map_err(output_error)?;
            }
            drawing?;
            Ok(0)
        }
    }
}

/// Render a witness as Mermaid and publish it, warning about actions no step took.
fn draw(
    diagram: &args::Diagram,
    input: workbench::WitnessDiagramInput<'_>,
) -> Result<(), workbench::Diagnostic> {
    let options = workbench::MermaidOptions {
        lanes: diagram.lanes.clone(),
        style: diagram.style.clone(),
        caption: diagram.caption.clone(),
        detail: diagram.detail,
    };
    let drawn = workbench::witness_mermaid(input, &options);
    for action in &drawn.unused_actions {
        note(&format!(
            "style or lane action {action} matched no step of this witness"
        ));
    }
    for variable in &drawn.unknown_variables {
        note(&format!(
            "style variable {variable} is not a variable of the model"
        ));
    }
    files::publish(&diagram.path, drawn.text.as_bytes())
}

fn check_all(
    mut out: impl Write,
    model: &std::path::Path,
    options: &workbench::CheckOptions,
    trace_dir: Option<&std::path::Path>,
    json: bool,
    verdict_words: bool,
) -> Result<u8, workbench::Diagnostic> {
    let mut source_sha256 = None;
    let prepared =
        result_json::source(model, json.then_some(&mut source_sha256)).and_then(|document| {
            workbench::describe(&document).map(|description| (document, description))
        });
    let (document, description) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            if json {
                result_json::Batch::begin(
                    &mut out,
                    options,
                    source_sha256.as_deref(),
                    None,
                    trace_dir.is_some(),
                    Some(&error),
                )?
                .finish(&mut out, None, &Tally::default())?;
            }
            return Err(error);
        }
    };
    let setup = trace_dir.map_or(Ok(()), |directory| {
        std::fs::create_dir_all(directory)
            .map_err(|error| args::input(format!("cannot create {}: {error}", directory.display())))
    });
    let mut batch = json
        .then(|| {
            result_json::Batch::begin(
                &mut out,
                options,
                source_sha256.as_deref(),
                Some(&description.model),
                trace_dir.is_some(),
                setup.as_ref().err(),
            )
        })
        .transpose()?;
    let mut tally = Tally::default();
    if let Err(error) = setup {
        if let Some(mut batch) = batch {
            for query in &description.queries {
                batch.row(&mut out, query, None, None, None)?;
            }
            tally.unstarted = description.queries.len();
            batch.finish(&mut out, Some(description.queries.len()), &tally)?;
        }
        return Err(error);
    }
    for query in &description.queries {
        let label = render::query(query);
        match workbench::check_with_options(&document, &query.scenario, &query.property, options) {
            Ok(report) => {
                let status = Status::of(&report);
                if report.outcome == workbench::Outcome::Cutoff {
                    tally.work_cutoffs += 1;
                } else {
                    tally.completed += 1;
                }
                tally.expected += usize::from(report.expectation.is_some());
                // Save the witness first, so a failed write is the query's line.
                let saved = match (trace_dir, &report.witness) {
                    (Some(directory), Some(_)) => {
                        let name = format!("{}-{}.trace.json", query.scenario, query.property);
                        workbench::encode_trace(&report).and_then(|bytes| {
                            files::replace(&directory.join(&name), &bytes)?;
                            Ok(Some(result_json::SavedTrace {
                                name,
                                sha256: json.then(|| result_json::sha256(&bytes)),
                            }))
                        })
                    }
                    _ => Ok(None),
                };
                if let Some(batch) = &mut batch {
                    let trace = result_json::batch_trace(trace_dir.is_some(), &saved);
                    batch.row(
                        &mut out,
                        query,
                        Some(&report),
                        saved.as_ref().err(),
                        Some(trace),
                    )?;
                } else if verdict_words {
                    render::verdict_row(&mut out, &label, &report, saved.is_err())
                        .map_err(output_error)?;
                } else {
                    let word = if saved.is_ok() {
                        status.word()
                    } else {
                        "error"
                    };
                    let expect = report
                        .expectation
                        .map_or("none", |e| render::verdict(e.outcome()));
                    writeln!(
                        out,
                        "{word:<10} {label} verdict={} expect={expect} work={} states={}",
                        render::verdict(report.outcome),
                        report.stats.work,
                        report.stats.states
                    )
                    .map_err(output_error)?;
                }
                match saved {
                    Ok(_) => {
                        if status == Status::Failed && report.expectation.is_some() {
                            note_failure(&report);
                        }
                        tally.count(status);
                    }
                    Err(error) => {
                        let _ = writeln!(io::stderr().lock(), "error: {label}: {error}");
                        tally.errors += 1;
                    }
                }
            }
            Err(error) => {
                if let Some(batch) = &mut batch {
                    batch.row(&mut out, query, None, Some(&error), None)?;
                } else if verdict_words {
                    writeln!(out, "diagnostic {label}").map_err(output_error)?;
                } else {
                    writeln!(out, "{:<10} {label}", "error").map_err(output_error)?;
                }
                let _ = writeln!(io::stderr().lock(), "error: {label}: {error}");
                tally.errors += 1;
                tally.check_diagnostics += 1;
            }
        }
    }
    if let Some(batch) = batch {
        batch.finish(&mut out, Some(description.queries.len()), &tally)?;
    } else if verdict_words {
        writeln!(
            out,
            "queries={} exit_ok={} exit_failed={} exit_cutoff={} exit_errors={} with_expect={}",
            description.queries.len(),
            tally.passed,
            tally.failed,
            tally.cutoff,
            tally.errors,
            tally.expected
        )
        .map_err(output_error)?;
    } else {
        writeln!(
            out,
            "queries={} ok={} failed={} cutoff={} errors={} with_expect={}",
            description.queries.len(),
            tally.passed,
            tally.failed,
            tally.cutoff,
            tally.errors,
            tally.expected
        )
        .map_err(output_error)?;
    }
    Ok(tally.code())
}

/// A query's result as the exit status sees it. With an `expect` clause the declared
/// verdict passes; without one, holds, found and instance-found pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Passed,
    Failed,
    Cutoff,
}

impl Status {
    fn of(report: &workbench::CheckReport) -> Self {
        Self::from_verdict(report.outcome, report.judgement())
    }

    fn from_verdict(outcome: workbench::Outcome, judgement: Option<workbench::Judgement>) -> Self {
        use workbench::{Judgement, Outcome};
        match (judgement, outcome) {
            (Some(Judgement::Met), _) => Self::Passed,
            (Some(Judgement::Unmet), _) => Self::Failed,
            (Some(Judgement::Unresolved), _) | (None, Outcome::Cutoff) => Self::Cutoff,
            (None, Outcome::Holds | Outcome::Found | Outcome::InstanceFound) => Self::Passed,
            (None, Outcome::Violation | Outcome::Unreachable | Outcome::InstanceNotFound) => {
                Self::Failed
            }
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Passed => "ok",
            Self::Failed => "FAILED",
            Self::Cutoff => "cutoff",
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Passed => 0,
            Self::Failed => 1,
            Self::Cutoff => 3,
        }
    }
}

#[derive(Default)]
struct Tally {
    passed: usize,
    failed: usize,
    cutoff: usize,
    errors: usize,
    expected: usize,
    completed: usize,
    work_cutoffs: usize,
    check_diagnostics: usize,
    unstarted: usize,
}

impl Tally {
    fn count(&mut self, status: Status) {
        match status {
            Status::Passed => self.passed += 1,
            Status::Failed => self.failed += 1,
            Status::Cutoff => self.cutoff += 1,
        }
    }

    /// An error outranks a failed query, which outranks a cutoff.
    fn code(&self) -> u8 {
        if self.errors > 0 {
            2
        } else if self.failed > 0 {
            1
        } else if self.cutoff > 0 {
            3
        } else {
            0
        }
    }
}

/// Name the query whose verdict differs from its `expect` clause.
fn note_failure(report: &workbench::CheckReport) {
    if let Some(expectation) = report.expectation {
        let selection = &report.selection;
        let _ = writeln!(
            io::stderr().lock(),
            "expectation failed: {} {} in {} expects {}, got {}",
            expectation.query_keyword(),
            selection.property,
            selection.scenario,
            render::verdict(expectation.outcome()),
            render::verdict(report.outcome)
        );
    }
}

fn note(message: &str) {
    let _ = writeln!(io::stderr().lock(), "note: {message}");
}

fn output_error(error: io::Error) -> workbench::Diagnostic {
    args::input(format!("cannot write report: {error}"))
}
