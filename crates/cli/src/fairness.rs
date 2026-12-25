//! Report exact results for selected, source-bound fairness settings.

use std::{io::Write, path::PathBuf};

use model_workbench::{
    CheckOptions, CheckReport, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Outcome,
    TriggerCoverage, compare_fairness, decode_instance, encode_trace, replay,
};

use crate::{files, output_error, render};

pub(crate) struct Request {
    pub model: PathBuf,
    pub property: String,
    pub scenarios: Vec<String>,
    pub instance: Option<PathBuf>,
    pub trace_dir: Option<PathBuf>,
    pub work_limit: Option<u64>,
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    let instance = request
        .instance
        .as_deref()
        .map(|path| decode_instance(&document, &files::instance(path)?))
        .transpose()?;
    let scenarios: Vec<_> = request.scenarios.iter().map(String::as_str).collect();
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let comparison = compare_fairness(
        &document,
        &request.property,
        &scenarios,
        instance.as_ref(),
        &CheckOptions {
            work_limit: Some(limit),
            ..Default::default()
        },
    )?;
    if let Some(directory) = &request.trace_dir {
        std::fs::create_dir_all(directory).map_err(|error| {
            crate::args::input(format!("cannot create {}: {error}", directory.display()))
        })?;
    }

    let mut sufficient = None;
    let mut partial_comparison = !comparison.unstarted.is_empty();
    let mut errors = false;
    let mut evidence = Evidence {
        remaining: limit - comparison.work,
        verified_work: 0,
        partial: false,
    };
    for (index, probe) in comparison.probes.iter().enumerate() {
        let name = &probe.scenario;
        let report = match &probe.check.result {
            Ok(report) => report,
            Err(error) => {
                let cutoff = error.kind == DiagnosticKind::Cutoff;
                let verdict = if cutoff { "cutoff" } else { "error" };
                partial_comparison = true;
                errors |= !cutoff;
                writeln!(
                    out,
                    "scenario={name} verdict={verdict} work={} detail={error}",
                    probe.check.work
                )
                .map_err(output_error)?;
                continue;
            }
        };
        let trigger = match &probe.check.trigger_coverage {
            TriggerCoverage::Observed { scans, .. } if scans.exhaustive => {
                if scans
                    .responses
                    .iter()
                    .any(|response| response.immediate > 0 || response.pending > 0)
                {
                    "seen"
                } else {
                    "absent"
                }
            }
            _ => "partial",
        };
        write!(
            out,
            "scenario={name} verdict={} work={} triggers={trigger}",
            render::verdict(report.outcome),
            probe.check.work,
        )
        .map_err(output_error)?;
        match report.outcome {
            Outcome::Holds => {
                sufficient.get_or_insert(name.as_str());
            }
            Outcome::Violation => {
                let path = request
                    .trace_dir
                    .as_ref()
                    .map(|directory| directory.join(format!("{:02}-{name}.trace.json", index + 1)));
                match evidence.recheck(&document, report) {
                    Ok(Some(bytes)) => {
                        write!(out, " evidence=replayed").map_err(output_error)?;
                        if let Some(path) = path {
                            match files::publish(&path, &bytes) {
                                Ok(()) => write!(out, " trace={path:?}").map_err(output_error)?,
                                Err(error) => {
                                    errors = true;
                                    evidence.partial = true;
                                    write!(out, " trace_error={error}").map_err(output_error)?;
                                }
                            }
                        }
                    }
                    Ok(None) => write!(out, " evidence=unstarted").map_err(output_error)?,
                    Err(error) => {
                        let cutoff = error.kind == DiagnosticKind::Cutoff;
                        let status = if cutoff { "cutoff" } else { "error" };
                        errors |= !cutoff;
                        write!(out, " evidence={status} detail={error}").map_err(output_error)?;
                    }
                }
            }
            Outcome::Cutoff => partial_comparison = true,
            _ => {
                return Err(crate::args::input(
                    "fairness comparison returned a non-temporal result",
                ));
            }
        }
        writeln!(out).map_err(output_error)?;
    }
    for name in &comparison.unstarted {
        writeln!(out, "scenario={name} verdict=unstarted").map_err(output_error)?;
    }
    let comparison_status = if partial_comparison {
        "partial"
    } else {
        "complete"
    };
    let evidence_status = if evidence.partial {
        "partial"
    } else {
        "complete"
    };
    writeln!(
        out,
        "sufficient={} comparison={comparison_status} evidence={evidence_status} check_work={} verified_replay_work={} work_limit={limit}",
        sufficient.unwrap_or("-"),
        comparison.work,
        evidence.verified_work,
    )
    .map_err(output_error)?;
    Ok(if errors {
        2
    } else if partial_comparison || evidence.partial {
        3
    } else {
        u8::from(sufficient.is_none())
    })
}

struct Evidence {
    remaining: u64,
    verified_work: u64,
    partial: bool,
}

impl Evidence {
    fn recheck(
        &mut self,
        document: &Document,
        report: &CheckReport,
    ) -> Result<Option<Vec<u8>>, Diagnostic> {
        if self.remaining == 0 {
            self.partial = true;
            return Ok(None);
        }
        match replay_exact(document, report, self.remaining) {
            Ok((bytes, work)) => {
                self.remaining -= work;
                self.verified_work += work;
                Ok(Some(bytes))
            }
            Err(error) => {
                // A failed replay does not return its charged prefix. Stop
                // replaying so no subsequent attempt can reuse that budget.
                self.remaining = 0;
                self.partial = true;
                Err(error)
            }
        }
    }
}

fn replay_exact(
    document: &Document,
    report: &CheckReport,
    remaining: u64,
) -> Result<(Vec<u8>, u64), Diagnostic> {
    let bytes = encode_trace(report)?;
    let checked = replay(document, &bytes, Some(remaining))?;
    if checked.selection != report.selection
        || Some(&checked.instance) != report.instance.as_ref()
        || Some(&checked.witness) != report.witness.as_ref()
        || checked.lasso != report.lasso
    {
        return Err(Diagnostic {
            kind: DiagnosticKind::InvalidReplay,
            message: "replayed fairness counterexample differs from its check".into(),
            span: None,
        });
    }
    Ok((bytes, checked.work))
}
