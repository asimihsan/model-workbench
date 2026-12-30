use std::{borrow::Cow, io::Write};

use model_workbench::{
    ContrastStatus, Diagnostic, TemporalDistinguishingOptions, TemporalScheduleFinding,
    find_distinguishing_lasso,
};
use model_workbench_protocol::{
    WorkUnits,
    contrast::distinguish_temporal::{Finding, Progress, Report, Schema},
};

use super::{Request, distinguish::phase, json, publication, render_report};
use crate::{check::versioned, files, output_error, result_json};

pub(super) fn run(
    out: &mut impl Write,
    request: &Request,
    limits: TemporalDistinguishingOptions,
) -> Result<u8, Diagnostic> {
    let mut source = None;
    let result = result_json::source(&request.model, Some(&mut source)).and_then(|document| {
        if let Some(directory) = &request.trace_dir {
            files::prepare_trace_directory(directory)?;
        }
        find_distinguishing_lasso(
            &document,
            &request.property,
            &request.baseline,
            &request.alternative,
            limits,
        )
    });
    let verified = match result.as_ref().map(|report| &report.finding) {
        Ok(TemporalScheduleFinding::Distinguished(contrast)) => Some(contrast.as_ref()),
        _ => None,
    };
    let publication = publication::save(request.trace_dir.as_deref(), verified);
    if request.json {
        let progress = result.as_ref().ok().map(|report| Progress {
            shared_lassos: WorkUnits(report.shared_lassos as u64),
            open_alternatives: WorkUnits(report.open_alternatives as u64),
            search_work: WorkUnits(report.search_work),
            verification_charge: WorkUnits(report.verification_charge),
        });
        let finding = match result.as_ref().map(|report| &report.finding) {
            Err(error) => Finding::Error {
                diagnostic: versioned::diagnostic(error),
            },
            Ok(TemporalScheduleFinding::BoundsReached) => Finding::BoundsReached {},
            Ok(TemporalScheduleFinding::Cutoff(cutoff)) => Finding::Cutoff {
                phase: phase(*cutoff),
            },
            Ok(TemporalScheduleFinding::Distinguished(contrast)) => Finding::Distinguished {
                witness: Cow::Borrowed(
                    &contrast
                        .baseline
                        .trace
                        .as_ref()
                        .expect("verified temporal distinction")
                        .replay()
                        .witness,
                ),
                verification: Box::new(json::typed(
                    request,
                    source.clone(),
                    None,
                    None,
                    Ok(contrast),
                    &publication,
                    None,
                )),
            },
        };
        let document = Report {
            schema: Schema::V1,
            engine: versioned::engine(),
            source_sha256: source.map(Cow::Owned),
            property: request.property.as_str().into(),
            baseline: request.baseline.as_str().into(),
            alternative: request.alternative.as_str().into(),
            work_limit: WorkUnits(limits.work_limit),
            prefix_limit: WorkUnits(limits.prefix_steps as u64),
            loop_limit: WorkUnits(limits.loop_steps as u64),
            value_limit: WorkUnits(limits.path_values as u64),
            progress,
            result: finding,
        };
        serde_json::to_writer(&mut *out, &document).map_err(|error| output_error(error.into()))?;
        writeln!(out).map_err(output_error)?;
    } else if let Ok(report) = &result {
        writeln!(
            out,
            "Bounded progress comparison of {} in {} and {}",
            report.property, report.baseline, report.alternative,
        )
        .map_err(output_error)?;
        writeln!(
            out,
            "prefix_limit={} loop_limit={} value_limit={} work_limit={} shared_lassos={} open_alternatives={} search_work={} verification_charge={}",
            limits.prefix_steps, limits.loop_steps, limits.path_values, limits.work_limit,
            report.shared_lassos, report.open_alternatives, report.search_work, report.verification_charge,
        ).map_err(output_error)?;
        match &report.finding {
            TemporalScheduleFinding::BoundsReached => {
                writeln!(
                    out,
                    "Reached the configured bounds without a verified distinction."
                )
                .map_err(output_error)?;
            }
            TemporalScheduleFinding::Cutoff(cutoff) => {
                writeln!(out, "Inconclusive during {cutoff:?}.").map_err(output_error)?;
            }
            TemporalScheduleFinding::Distinguished(contrast) => {
                writeln!(out, "Verified a distinguishing baseline lasso.").map_err(output_error)?;
                render_report(out, contrast).map_err(output_error)?;
                publication.render(out).map_err(output_error)?;
            }
        }
    }
    if let Some(error) = publication.error() {
        return Err(error);
    }
    match result?.finding {
        TemporalScheduleFinding::BoundsReached => Ok(0),
        TemporalScheduleFinding::Cutoff(_) => Ok(3),
        TemporalScheduleFinding::Distinguished(contrast) => match contrast.status {
            ContrastStatus::Complete => Ok(0),
            ContrastStatus::Cutoff(_) => Ok(3),
            ContrastStatus::Error(error) => Err(error),
        },
    }
}
