//! Execute a validated replay request and publish any drawing.

use std::{io::Write, path::PathBuf};

use model_workbench as workbench;

use crate::{diagram, files, output_error, render, replay_shortening};

pub(crate) enum Mode {
    Plain,
    ExplainFairness,
    ExplainGuards(u64),
    Shorten(PathBuf),
}

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) trace: PathBuf,
    pub(crate) work_limit: Option<u64>,
    pub(crate) mode: Mode,
    pub(crate) diagram: Option<diagram::Request>,
}

pub(crate) fn run(mut out: impl Write, request: Request) -> Result<u8, workbench::Diagnostic> {
    let diagram = request.diagram.map(diagram::Request::load).transpose()?;
    let document = files::source(&request.model)?;
    let bytes = files::trace(&request.trace)?;
    let options = workbench::ReplayOptions {
        work_limit: request.work_limit,
        ..Default::default()
    };
    let (report, fairness, disabling_edges, guards) = match request.mode {
        Mode::Shorten(path) => {
            return replay_shortening::run(&mut out, &document, &bytes, &options, &path);
        }
        Mode::ExplainGuards(guard_work) => {
            let observed =
                workbench::replay_with_fairness_guards(&document, &bytes, &options, guard_work)?;
            (
                observed.transitions.replay.report,
                observed.transitions.replay.fairness,
                observed.transitions.disabling_edges,
                Some(observed.guards),
            )
        }
        Mode::ExplainFairness => {
            let observed =
                workbench::replay_with_fairness_transitions(&document, &bytes, &options)?;
            (
                observed.replay.report,
                observed.replay.fairness,
                observed.disabling_edges,
                None,
            )
        }
        Mode::Plain => (
            workbench::replay_with_options(&document, &bytes, &options)?,
            None,
            Vec::new(),
            None,
        ),
    };
    let drawing = diagram
        .as_ref()
        .map(|diagram| {
            diagram.draw(workbench::WitnessDiagramInput {
                selection: &report.selection,
                instance: Some(&report.instance),
                ending: workbench::WitnessEnding::Replayed,
                witness: &report.witness,
                lasso: report.lasso.as_ref(),
            })
        })
        .transpose();
    render::replay(&mut out, &report).map_err(output_error)?;
    if matches!(request.mode, Mode::ExplainFairness | Mode::ExplainGuards(_)) {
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
