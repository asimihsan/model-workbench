//! Execution and output for one declared or ad hoc check.

use std::{io::Write, path::PathBuf};

use model_workbench as workbench;

use crate::{
    diagram,
    exit::{Status, note_failure},
    files, note, output_error, render, result_json,
};

mod batch;
mod ordered;
mod quality;
#[cfg(feature = "behavioral-reduction-study")]
pub(crate) mod reduced;
pub(crate) mod selection;
mod trace_output;
pub(crate) mod versioned;
pub(crate) use batch::{BatchOutput, BatchRequest, run_batch};

#[derive(Clone, Copy)]
pub(crate) enum Output {
    Text,
    Json,
}

impl Output {
    pub(crate) fn select(json: bool) -> Self {
        if json { Self::Json } else { Self::Text }
    }

    pub(crate) fn is_json(self) -> bool {
        matches!(self, Self::Json)
    }
}

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) scenario: String,
    pub(crate) property: String,
    pub(crate) options: workbench::CheckOptions,
    pub(crate) progress: bool,
    pub(crate) quality: bool,
    pub(crate) output: Output,
    pub(crate) ad_hoc: bool,
    pub(crate) declared_or_ad_hoc: bool,
    pub(crate) derived_model: Option<PathBuf>,
    pub(crate) trace: Option<PathBuf>,
    pub(crate) replace_trace: bool,
    pub(crate) instance: Option<PathBuf>,
    pub(crate) instance_out: Option<PathBuf>,
    pub(crate) diagram: Option<diagram::Request>,
}

fn publish_derived<'a>(
    source: &str,
    path: Option<&std::path::Path>,
    pinned: bool,
    artifacts: impl IntoIterator<Item = Option<&'a std::path::Path>>,
) -> Result<(), workbench::Diagnostic> {
    if pinned {
        return Err(crate::args::input(
            "an undeclared query cannot use --instance",
        ));
    }
    let mut artifacts = artifacts.into_iter().flatten().peekable();
    match path {
        Some(path) => {
            trace_output::check_aliases(path, artifacts)?;
            files::publish(path, source.as_bytes())
        }
        None if artifacts.peek().is_some() => Err(crate::args::input(
            "ad hoc evidence requires --derived-model",
        )),
        None => Ok(()),
    }
}

pub(crate) fn run(mut out: impl Write, request: Request) -> Result<u8, workbench::Diagnostic> {
    let Request {
        model,
        scenario,
        property,
        options,
        progress,
        quality,
        output,
        ad_hoc,
        declared_or_ad_hoc,
        derived_model,
        trace,
        replace_trace,
        instance,
        instance_out,
        diagram,
    } = request;
    let diagram = diagram.map(diagram::Request::load).transpose()?;
    let json = output.is_json();
    let mut record = json.then(|| {
        result_json::Check::new(&scenario, &property, &options, progress, instance.is_some())
    });
    if let Some(record) = &mut record {
        record.ad_hoc = ad_hoc;
    }
    let checked = (|| {
        if replace_trace && let Some(path) = trace.as_deref() {
            trace_output::check_aliases(
                path,
                [
                    derived_model.as_deref(),
                    instance_out.as_deref(),
                    diagram.as_ref().map(|diagram| diagram.path.as_path()),
                ]
                .into_iter()
                .flatten(),
            )?;
        }
        let document = if ad_hoc || declared_or_ad_hoc {
            let bytes = files::source_bytes(&model)?;
            let original_sha256 = result_json::sha256(&bytes);
            if let Some(record) = &mut record {
                if ad_hoc {
                    record.baseline_source_sha256 = Some(original_sha256.clone());
                } else {
                    record.source_sha256 = Some(original_sha256.clone());
                }
            }
            let source = files::source_text(&model, &bytes)?;
            let (derived, document) = if declared_or_ad_hoc {
                workbench::prepare_declared_or_ad_hoc(source, &scenario, &property)?
            } else {
                let (derived, document) = workbench::prepare_ad_hoc(source, &scenario, &property)?;
                (Some(derived), document)
            };
            if let Some(record) = &mut record {
                record.ad_hoc = derived.is_some();
                record.baseline_source_sha256 = derived.as_ref().map(|_| original_sha256);
                record.source_sha256 = Some(document.source_sha256().to_owned());
            }
            if let Some(derived) = derived {
                publish_derived(
                    &derived,
                    derived_model.as_deref(),
                    instance.is_some(),
                    [
                        trace.as_deref(),
                        instance_out.as_deref(),
                        diagram.as_ref().map(|diagram| diagram.path.as_path()),
                    ],
                )?;
                if declared_or_ad_hoc && !json {
                    note("query synthesized without an expectation");
                }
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
            Ok((observed.result?, observed.progress, None))
        } else {
            if quality {
                let query = workbench::describe_query(&document, &scenario, &property)?;
                let (checked, observation) = quality::check(&document, &query, &options);
                return Ok((
                    checked?,
                    None,
                    observation.map(|observation| (render::query(&query), observation)),
                ));
            }
            let report = if let Some(instance) = &instance {
                workbench::check_instance_with_options(
                    &document, &scenario, &property, instance, &options,
                )?
            } else {
                workbench::check_with_options(&document, &scenario, &property, &options)?
            };
            Ok((report, None, None))
        }
    })();
    let (report, snapshot, observation) = match checked {
        Ok(checked) => checked,
        Err(error) => {
            if let Some(path) = trace.as_deref() {
                trace_output::note_existing(path);
            }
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
            workbench::encode_instance(&report).and_then(|bytes| files::publish(path, &bytes))
        })
        .transpose();
    let publication = trace.as_deref().map_or(Ok(None), |path| {
        trace_output::write(
            path,
            Some(&report),
            replace_trace,
            [
                Some(model.as_path()),
                instance.as_deref(),
                derived_model.as_deref(),
                instance_out.as_deref(),
                diagram.as_ref().map(|diagram| diagram.path.as_path()),
                diagram
                    .as_ref()
                    .and_then(|diagram| diagram.style_source.as_deref()),
            ]
            .into_iter()
            .flatten(),
        )
    });
    let drawing = diagram
        .as_ref()
        .map(|diagram| {
            let witness = report.witness.as_ref();
            let ending = workbench::WitnessEnding::for_outcome(report.outcome);
            match (witness, ending) {
                (Some(witness), Some(ending)) => diagram.draw(workbench::WitnessDiagramInput {
                    selection: &report.selection,
                    instance: report.instance.as_ref(),
                    ending,
                    witness,
                    lasso: report.lasso.as_ref(),
                }),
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
        if let Ok(Some(digest)) = &publication {
            record.trace["sha256"] = serde_json::Value::String(digest.clone());
        }
        record.configuration = result_json::evidence(instance_out.is_some(), &configuration);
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
        if let Some((label, observation)) = observation {
            observation.render(&mut out, &label).map_err(output_error)?;
        }
        if progress && report.outcome == workbench::Outcome::Cutoff {
            render::cutoff_progress(&mut out, snapshot.as_ref()).map_err(output_error)?;
        }
    }
    publication?;
    configuration?;
    drawing?;
    let status = Status::of(&report);
    if !json && let (Some(expectation), Some(judgement)) = (report.expectation, report.judgement())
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
