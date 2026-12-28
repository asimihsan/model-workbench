use std::{
    collections::BTreeSet,
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
};

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, GroundedAction, Judgement,
    QualityProbe, QualityReport, SOURCE_BYTE_LIMIT, decode_instance, inspect_quality,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{args, files, output_error, render, result_json};

mod branch;
mod expectation;
use expectation::Expectation;

const MAX_PROBES: usize = 128;

pub(crate) struct Request {
    model: PathBuf,
    manifest: PathBuf,
    work_limit: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: String,
    probes: Vec<Probe>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe {
    id: String,
    scenario: String,
    property: String,
    instance: Option<PathBuf>,
    probe: Operation,
    #[serde(default, deserialize_with = "expectation::present")]
    expect: Option<Expectation>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    Actions {},
    Trigger {},
    Fault {},
    Branch {
        source_sha256: String,
        start: usize,
        end: usize,
    },
    Witness {
        trace: PathBuf,
        required: Vec<GroundedAction>,
    },
}

impl Operation {
    fn name(&self) -> &'static str {
        match self {
            Self::Actions {} => "actions",
            Self::Trigger {} => "trigger",
            Self::Fault {} => "fault",
            Self::Branch { .. } => "branch",
            Self::Witness { .. } => "witness",
        }
    }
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
    let bytes = files::read(&request.manifest, SOURCE_BYTE_LIMIT, DiagnosticKind::Input)?;
    let manifest: Manifest = serde_json::from_slice(&bytes)
        .map_err(|error| args::input(format!("invalid quality manifest: {error}")))?;
    let version = match manifest.schema.as_str() {
        "model-workbench/quality-probes/v1" => 1,
        "model-workbench/quality-probes/v2" => 2,
        "model-workbench/quality-probes/v3" => 3,
        _ => return Err(args::input("unsupported quality manifest schema")),
    };
    let mut ids = BTreeSet::new();
    if manifest.probes.is_empty()
        || manifest.probes.len() > MAX_PROBES
        || manifest
            .probes
            .iter()
            .any(|probe| probe.id.is_empty() || !ids.insert(&probe.id))
    {
        return Err(args::input(format!(
            "quality manifest needs 1 to {MAX_PROBES} probes with unique, nonempty ids"
        )));
    }
    let mut asserted = manifest
        .probes
        .iter()
        .filter(|probe| probe.expect.is_some());
    if version == 1 && asserted.clone().next().is_some() {
        return Err(args::input(
            "quality probes v1 does not accept expectations",
        ));
    }
    if version >= 2 && asserted.clone().next().is_none() {
        return Err(args::input(format!(
            "quality probes v{version} requires at least one expectation"
        )));
    }
    for probe in &manifest.probes {
        if version < 3
            && (matches!(probe.probe, Operation::Branch { .. })
                || probe.expect.as_ref().is_some_and(Expectation::is_branch))
        {
            return Err(args::input("branch coverage requires quality probes v3"));
        }
    }
    for probe in &mut asserted {
        let expectation = probe.expect.as_ref().expect("filtered to assertions");
        match (&probe.probe, expectation.is_branch()) {
            (Operation::Trigger {}, false) | (Operation::Branch { .. }, true) => {}
            (_, true) => {
                return Err(args::input(
                    "only branch probes accept arm coverage expectations",
                ));
            }
            _ => {
                return Err(args::input(
                    "only trigger probes accept pending coverage expectations",
                ));
            }
        }
    }
    let directory = request.manifest.parent().unwrap_or(Path::new("."));
    let mut work = 0;
    let mut lower_bound = false;
    let mut error = false;
    let mut cutoff = false;
    let mut unmet = false;
    write!(
        out,
        "{{\"schema\":\"model-workbench/quality/v{version}\",\"engine\":"
    )
    .map_err(output_error)?;
    write_json(&mut out, &result_json::engine())?;
    write!(out, ",\"source_sha256\":").map_err(output_error)?;
    write_json(&mut out, document.source_sha256())?;
    write!(out, ",\"probes\":[").map_err(output_error)?;
    for (index, probe) in manifest.probes.iter().enumerate() {
        if index != 0 {
            write!(out, ",").map_err(output_error)?;
        }
        let mut row = json!({
            "id": probe.id, "kind": probe.probe.name(),
            "scenario": probe.scenario, "property": probe.property,
            "status": "unstarted", "evidence": null, "diagnostic": null,
        });
        if version >= 2 {
            row["expect"] = json!(probe.expect.as_ref().map(Expectation::describe));
            row["judgement"] = json!(probe.expect.as_ref().map(|_| "unresolved"));
            row["reason"] = json!(probe.expect.as_ref().map(|_| "unstarted"));
        }
        if lower_bound || work == request.work_limit {
            cutoff |= !lower_bound;
        } else {
            let report = execute(&document, directory, probe, request.work_limit - work);
            let diagnostic = match &report {
                Ok(report) => report.diagnostic(),
                Err(error) => Some(error),
            };
            row["status"] = match diagnostic {
                Some(diagnostic) if diagnostic.kind == DiagnosticKind::Cutoff => {
                    cutoff = true;
                    json!("cutoff")
                }
                Some(_) => {
                    error = true;
                    json!("error")
                }
                None => json!("complete"),
            };
            row["diagnostic"] = json!(diagnostic.map(result_json::diagnostic));
            if let Some(expectation) = &probe.expect {
                match expectation.judge(&report) {
                    Ok((judgement, reason)) => {
                        unmet |= judgement == Judgement::Unmet;
                        row["judgement"] = json!(render::judgement(judgement));
                        row["reason"] = json!(reason);
                    }
                    Err(diagnostic) => {
                        error = true;
                        row["status"] = json!("error");
                        row["reason"] = json!("error");
                        row["diagnostic"] = result_json::diagnostic(&diagnostic);
                    }
                }
            }
            if let Ok(report) = report {
                work += report.work();
                lower_bound |= report.work_is_lower_bound();
                row["evidence"] = report.evidence();
            }
        }
        write_json(&mut out, &row)?;
    }
    let (status, code) = if error {
        ("error", 2)
    } else if cutoff {
        ("cutoff", if unmet { 1 } else { 3 })
    } else {
        ("complete", u8::from(unmet))
    };
    writeln!(out,
        "],\"status\":\"{status}\",\"work\":\"{work}\",\"work_limit\":\"{}\",\"work_is_lower_bound\":{lower_bound}}}",
        request.work_limit,
    ).map_err(output_error)?;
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
            .and_then(Expectation::projection)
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

    fn evidence(&self) -> Value {
        match self {
            Self::Standard(report) => evidence(report),
            Self::Branch(report) => report.evidence(),
        }
    }
}

fn evidence(report: &QualityReport) -> Value {
    let check = report.check.as_ref();
    let mut evidence = json!({
        "finding": report.finding,
        "work": report.work.to_string(),
        "work_is_lower_bound": report.work_is_lower_bound,
        "selection": {
            "model": report.selection.model,
            "scenario": report.selection.scenario,
            "property": report.selection.property,
            "scope": report.selection.scope,
            "bindings": report.selection.bindings,
        },
        "requested_instance": report.requested_instance,
        "result": check.and_then(|check| check.result.as_ref().ok()).map(|result| json!({
            "verdict": render::verdict(result.outcome),
            "states": result.stats.states.to_string(),
            "named_edges": result.stats.named_edges.to_string(),
            "has_witness": result.witness.is_some(),
        })),
        "trigger_coverage": check.map(|check| result_json::trigger_coverage(&check.trigger_coverage)),
        "verified_witness": report.witness,
    });
    if let Some(projection) = &report.entity_projection {
        evidence["entity_projection"] = json!(projection);
    }
    if let Some(activity) = &report.action_activity {
        evidence["action_activity"] = json!({
            "exhaustive": activity.exhaustive,
            "initialized_instances": activity.initialized_instances.to_string(),
            "rows": activity.rows.iter().map(|row| json!({
                "action": row.action,
                "named": row.named.to_string(),
                "changing": row.changing.to_string(),
                "finding": row.finding,
            })).collect::<Vec<_>>(),
        });
    }
    evidence
}
