use std::{
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
};

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Judgement, QualityProbe,
    QualityReport, SOURCE_BYTE_LIMIT, decode_instance, inspect_quality,
};
use model_workbench_protocol::{
    WorkUnits,
    quality::manifest::{MANIFEST_BYTE_LIMIT, Manifest, Operation, Probe},
    quality::v3::{
        ActionActivity, ActionActivityRow, Assertion, CheckResult, Evidence,
        ProbeReport as WireProbe, ProbeStatus, ReportCompletion, ReportEngine, ReportSchema,
        ReportStatus, StandardEvidence,
    },
};

use crate::{args, files, output_error};

mod branch;
mod convert;
pub(crate) use convert::trigger_coverage;
mod expectation;

pub(crate) struct Request {
    model: PathBuf,
    manifest: PathBuf,
    work_limit: u64,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let manifest = args::required(&mut args, "MANIFEST")?.into();
    let mut work_limit = DEFAULT_WORK_LIMIT;
    if let Some(flag) = args.next() {
        if flag != "--work-limit" {
            return Err(args::input(
                "quality accepts only --work-limit after the manifest",
            ));
        }
        work_limit = args::text(&mut args, "--work-limit")?
            .parse()
            .map_err(|_| args::input("--work-limit requires an unsigned integer"))?;
        if args.next().is_some() {
            return Err(args::input("unexpected additional quality arguments"));
        }
    }
    Ok(Request {
        model,
        manifest,
        work_limit,
    })
}

pub(crate) fn run(mut out: impl Write, request: Request) -> Result<u8, Diagnostic> {
    let document = files::source(&request.model)?;
    let bytes = files::read(
        &request.manifest,
        MANIFEST_BYTE_LIMIT,
        DiagnosticKind::Input,
    )?;
    let manifest = Manifest::decode(&bytes)
        .map_err(|error| args::input(format!("invalid quality manifest: {error}")))?;
    let version = manifest.schema.number();
    let directory = request.manifest.parent().unwrap_or(Path::new("."));
    let mut work = 0;
    let mut lower_bound = false;
    let mut error = false;
    let mut cutoff = false;
    let mut unmet = false;
    write!(out, "{{\"schema\":").map_err(output_error)?;
    write_json(&mut out, &ReportSchema::from(manifest.schema))?;
    write!(out, ",\"engine\":").map_err(output_error)?;
    write_json(
        &mut out,
        &ReportEngine {
            version: env!("CARGO_PKG_VERSION").into(),
            revision: option_env!("MODEL_WORKBENCH_REVISION").map(str::to_owned),
        },
    )?;
    write!(out, ",\"source_sha256\":").map_err(output_error)?;
    write_json(&mut out, document.source_sha256())?;
    write!(out, ",\"probes\":[").map_err(output_error)?;
    for (index, probe) in manifest.probes.iter().enumerate() {
        if index != 0 {
            write!(out, ",").map_err(output_error)?;
        }
        let mut row = WireProbe {
            id: probe.id.clone(),
            kind: (&probe.probe).into(),
            scenario: probe.scenario.clone(),
            property: probe.property.clone(),
            status: ProbeStatus::Unstarted,
            evidence: None,
            diagnostic: None,
            assertion: (version >= 2).then(|| Assertion {
                expect: probe.expect.clone(),
                judgement: probe
                    .expect
                    .as_ref()
                    .map(|_| model_workbench_protocol::quality::v3::Judgement::Unresolved),
                reason: probe.expect.as_ref().map(|_| "unstarted".into()),
            }),
        };
        if lower_bound || work == request.work_limit {
            cutoff |= !lower_bound;
        } else {
            let report = execute(&document, directory, probe, request.work_limit - work);
            let diagnostic = match &report {
                Ok(report) => report.diagnostic(),
                Err(error) => Some(error),
            };
            row.status = match diagnostic {
                Some(diagnostic) if diagnostic.kind == DiagnosticKind::Cutoff => {
                    cutoff = true;
                    ProbeStatus::Cutoff
                }
                Some(_) => {
                    error = true;
                    ProbeStatus::Error
                }
                None => ProbeStatus::Complete,
            };
            row.diagnostic = diagnostic.map(convert::diagnostic);
            if let Some(assertion) = &mut row.assertion
                && let Some(expectation) = &assertion.expect
            {
                match expectation::judge(expectation, &report) {
                    Ok((judgement, reason)) => {
                        unmet |= judgement == Judgement::Unmet;
                        assertion.judgement = Some(convert::judgement(judgement));
                        assertion.reason = reason.map(str::to_owned);
                    }
                    Err(diagnostic) => {
                        error = true;
                        row.status = ProbeStatus::Error;
                        assertion.reason = Some("error".into());
                        row.diagnostic = Some(convert::diagnostic(&diagnostic));
                    }
                }
            }
            if let Ok(report) = report {
                work += report.work();
                lower_bound |= report.work_is_lower_bound();
                row.evidence = Some(report.evidence()?);
            }
        }
        write_json(&mut out, &row)?;
    }
    let (status, code) = if error {
        (ReportStatus::Error, 2)
    } else if cutoff {
        (ReportStatus::Cutoff, if unmet { 1 } else { 3 })
    } else {
        (ReportStatus::Complete, u8::from(unmet))
    };
    let footer = serde_json::to_string(&ReportCompletion {
        status,
        work: WorkUnits(work),
        work_limit: WorkUnits(request.work_limit),
        work_is_lower_bound: lower_bound,
    })
    .map_err(|error| output_error(error.into()))?;
    writeln!(out, "],{}", footer.trim_start_matches('{')).map_err(output_error)?;
    Ok(code)
}

fn write_json(out: impl Write, value: &(impl serde::Serialize + ?Sized)) -> Result<(), Diagnostic> {
    serde_json::to_writer(out, value).map_err(|error| output_error(error.into()))
}

fn execute(
    document: &Document,
    directory: &Path,
    probe: &Probe,
    remaining: u64,
) -> Result<ProbeReport, Diagnostic> {
    if let Operation::Branch {
        source_sha256,
        start,
        end,
    } = &probe.probe
    {
        if probe.instance.is_some() {
            return Err(args::input(
                "a branch probe requires labeled exploration without a pinned instance",
            ));
        }
        if source_sha256 != document.source_sha256() {
            return Err(args::input(
                "the branch selection identifies a different model source",
            ));
        }
        if start >= end || *end > SOURCE_BYTE_LIMIT {
            return Err(args::input(
                "a branch selection needs an increasing source byte range",
            ));
        }
        return branch::inspect(
            document,
            &probe.scenario,
            &probe.property,
            *start..*end,
            remaining,
        )
        .map(Box::new)
        .map(ProbeReport::Branch);
    }
    let instance = probe
        .instance
        .as_ref()
        .map(|path| {
            let bytes = files::instance(&directory.join(path))?;
            decode_instance(document, &bytes)
        })
        .transpose()?;
    let bytes;
    let operation = match &probe.probe {
        Operation::Actions {} => QualityProbe::Actions,
        Operation::Trigger {} => probe
            .expect
            .as_ref()
            .and_then(|expectation| expectation.projection())
            .map_or(QualityProbe::Trigger, QualityProbe::EntityTrigger),
        Operation::Fault {} => QualityProbe::Fault,
        Operation::Branch { .. } => unreachable!("branch inspection is dispatched above"),
        Operation::Witness { trace, required } => {
            bytes = files::trace(&directory.join(trace))?;
            QualityProbe::Witness {
                trace: &bytes,
                required,
            }
        }
    };
    inspect_quality(
        document,
        &probe.scenario,
        &probe.property,
        instance.as_ref(),
        operation,
        Some(remaining),
    )
    .map(Box::new)
    .map(ProbeReport::Standard)
}

enum ProbeReport {
    Standard(Box<QualityReport>),
    Branch(Box<branch::Report>),
}

impl ProbeReport {
    fn diagnostic(&self) -> Option<&Diagnostic> {
        match self {
            Self::Standard(report) => report.diagnostic.as_ref(),
            Self::Branch(report) => report.diagnostic.as_ref(),
        }
    }

    fn work(&self) -> u64 {
        match self {
            Self::Standard(report) => report.work,
            Self::Branch(report) => report.work,
        }
    }

    fn work_is_lower_bound(&self) -> bool {
        matches!(self, Self::Standard(report) if report.work_is_lower_bound)
    }

    fn evidence(&self) -> Result<Evidence, Diagnostic> {
        match self {
            Self::Standard(report) => evidence(report),
            Self::Branch(report) => Ok(Evidence::Branch(report.evidence())),
        }
    }
}

fn evidence(report: &QualityReport) -> Result<Evidence, Diagnostic> {
    let check = report.check.as_ref();
    let action_activity = report
        .action_activity
        .as_ref()
        .map(|activity| {
            let rows = activity
                .rows
                .iter()
                .map(|row| ActionActivityRow {
                    action: row.action.clone(),
                    named: WorkUnits(row.named),
                    changing: WorkUnits(row.changing),
                    finding: row.finding,
                })
                .collect();
            ActionActivity::new(
                activity.exhaustive,
                WorkUnits(activity.initialized_instances),
                rows,
            )
            .map_err(|error| output_error(std::io::Error::other(error)))
        })
        .transpose()?;
    Ok(Evidence::Standard(Box::new(StandardEvidence {
        finding: report.finding,
        work: WorkUnits(report.work),
        work_is_lower_bound: report.work_is_lower_bound,
        selection: convert::selection(&report.selection),
        requested_instance: report.requested_instance.clone(),
        result: check
            .and_then(|check| check.result.as_ref().ok())
            .map(|result| CheckResult {
                verdict: convert::verdict(result.outcome),
                states: WorkUnits(result.stats.states),
                named_edges: WorkUnits(result.stats.named_edges),
                has_witness: result.witness.is_some(),
            }),
        trigger_coverage: check.map(|check| convert::trigger_coverage(&check.trigger_coverage)),
        verified_witness: report.witness.clone(),
        entity_projection: report.entity_projection.clone(),
        action_activity,
    })))
}
