//! Report exact results for selected, source-bound fairness settings.

mod json;
mod relaxation;

use std::{io::Write, path::PathBuf};

use model_workbench::{
    CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, FAIRNESS_AXIS_LIMIT,
    FairnessBudget, FairnessMinimality, FairnessSetting, FairnessTrace, Outcome, TriggerCoverage,
    compare_fairness, compare_fairness_minimality, compare_fairness_minimality_reusing_graph,
    compare_fairness_reusing_graph, decode_instance,
};

use crate::{files, output_error, render};

pub(crate) struct Request {
    pub model: PathBuf,
    pub property: String,
    pub scope: Scope,
    pub instance: Option<PathBuf>,
    pub trace_dir: Option<PathBuf>,
    pub work_limit: Option<u64>,
    pub reuse_graph: bool,
    pub json: bool,
}

pub(crate) enum Scope {
    Scenarios(Vec<String>),
    Settings(Vec<Setting>),
    Relaxation(String),
}

pub(crate) struct Setting {
    scenario: String,
    coordinates: Vec<u8>,
}

impl Setting {
    pub(crate) fn parse(value: &str) -> Result<Self, Diagnostic> {
        let malformed =
            || crate::args::input("--setting requires NAME=COORDINATES (for example NAME=1,0)");
        let (scenario, coordinates) = value.split_once('=').ok_or_else(malformed)?;
        if scenario.is_empty()
            || scenario.chars().any(char::is_whitespace)
            || coordinates.is_empty()
        {
            return Err(malformed());
        }
        let mut axes = Vec::new();
        for axis in coordinates.split(',') {
            if axes.len() == FAIRNESS_AXIS_LIMIT {
                return Err(crate::args::input("too many fairness coordinates"));
            }
            if axis.is_empty() || !axis.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(malformed());
            }
            axes.push(
                axis.parse::<u8>()
                    .map_err(|_| crate::args::input("fairness coordinates must be in 0..=255"))?,
            );
        }
        Ok(Self {
            scenario: scenario.to_owned(),
            coordinates: axes,
        })
    }

    fn write_coordinates(&self, out: &mut impl Write) -> std::io::Result<()> {
        for (index, axis) in self.coordinates.iter().enumerate() {
            if index > 0 {
                write!(out, ",")?;
            }
            write!(out, "{axis}")?;
        }
        Ok(())
    }
}

struct SettingSummary<'a> {
    settings: &'a [Setting],
    minimality: Vec<FairnessMinimality>,
}

impl SettingSummary<'_> {
    fn classification(&self, index: usize) -> (&'static str, Option<usize>) {
        match self.minimality[index] {
            FairnessMinimality::Minimal => ("minimal_among_listed", None),
            FairnessMinimality::Dominated { predecessor } => ("dominated", Some(predecessor)),
            FairnessMinimality::UnresolvedPredecessor { predecessor } => {
                ("unresolved_predecessor", Some(predecessor))
            }
            FairnessMinimality::Violates => ("violates", None),
            FairnessMinimality::Unresolved => ("unresolved", None),
        }
    }

    fn write_row(&self, out: &mut impl Write, index: usize) -> Result<(), Diagnostic> {
        let (label, predecessor) = self.classification(index);
        write!(out, " coordinates=").map_err(output_error)?;
        self.settings[index]
            .write_coordinates(out)
            .map_err(output_error)?;
        write!(out, " minimality={label}").map_err(output_error)?;
        if let Some(predecessor) = predecessor {
            write!(out, " predecessor={}", self.settings[predecessor].scenario)
                .map_err(output_error)?;
        }
        Ok(())
    }
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    if let Scope::Relaxation(scenario) = &request.scope {
        return relaxation::run(out, &request, scenario);
    }
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let mut source_sha256 = None;
    let mut instance = None;
    let prepared = (|| {
        let document =
            crate::result_json::source(&request.model, request.json.then_some(&mut source_sha256))?;
        instance = request
            .instance
            .as_deref()
            .map(|path| decode_instance(&document, &files::instance(path)?))
            .transpose()?;
        let options = CheckOptions {
            work_limit: Some(limit),
            ..Default::default()
        };
        let property = &request.property;
        let pinned = instance.as_ref();
        let (comparison, setting_summary) = match &request.scope {
            Scope::Scenarios(scenarios) => {
                let scenarios: Vec<_> = scenarios.iter().map(String::as_str).collect();
                let comparison = if request.reuse_graph {
                    compare_fairness_reusing_graph(
                        &document, property, &scenarios, pinned, &options,
                    )?
                    .0
                } else {
                    compare_fairness(&document, property, &scenarios, pinned, &options)?
                };
                (comparison, None)
            }
            Scope::Relaxation(_) => unreachable!("handled before comparison"),
            Scope::Settings(settings) => {
                let points: Vec<_> = settings
                    .iter()
                    .map(|setting| FairnessSetting {
                        scenario: &setting.scenario,
                        coordinates: &setting.coordinates,
                    })
                    .collect();
                let report = if request.reuse_graph {
                    compare_fairness_minimality_reusing_graph(
                        &document, property, &points, pinned, &options,
                    )?
                    .0
                } else {
                    compare_fairness_minimality(&document, property, &points, pinned, &options)?
                };
                (
                    report.comparison,
                    Some(SettingSummary {
                        settings,
                        minimality: report.minimality,
                    }),
                )
            }
        };
        Ok((document, comparison, setting_summary))
    })();
    let (document, comparison, setting_summary) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            if request.json {
                json::header(
                    out,
                    &request,
                    source_sha256.as_deref(),
                    instance.as_ref(),
                    Some(&error),
                )?;
                json::finish(out, None)?;
            }
            return Err(error);
        }
    };
    let setup = request.trace_dir.as_ref().map_or(Ok(()), |directory| {
        std::fs::create_dir_all(directory).map_err(|error| {
            crate::args::input(format!("cannot create {}: {error}", directory.display()))
        })
    });
    if request.json {
        json::header(
            out,
            &request,
            source_sha256.as_deref(),
            instance.as_ref(),
            setup.as_ref().err(),
        )?;
    } else if let Err(error) = setup {
        return Err(error);
    }
    if !request.json && setting_summary.is_some() {
        writeln!(out, "order=caller_coordinates universe=listed").map_err(output_error)?;
    }

    let mut sufficient = None;
    let mut sufficient_ordinal = None;
    let mut partial_comparison = !comparison.unstarted.is_empty();
    let mut errors = false;
    let mut evidence = FairnessBudget::new(limit);
    evidence.charge_checks(comparison.work)?;
    let mut publication_failed = false;
    for (index, probe) in comparison.probes.iter().enumerate() {
        let name = &probe.scenario;
        let report = match &probe.check.result {
            Ok(report) => report,
            Err(error) => {
                let cutoff = error.kind == DiagnosticKind::Cutoff;
                let verdict = if cutoff { "cutoff" } else { "error" };
                partial_comparison = true;
                errors |= !cutoff;
                if request.json {
                    json::row(
                        out,
                        index,
                        name,
                        Some(&probe.check),
                        setting_summary.as_ref(),
                        None,
                    )?;
                    continue;
                }
                write!(
                    out,
                    "scenario={name} verdict={verdict} work={}",
                    probe.check.work
                )
                .map_err(output_error)?;
                if let Some(settings) = &setting_summary {
                    write!(
                        out,
                        " triggers={}",
                        trigger_status(&probe.check.trigger_coverage)
                    )
                    .map_err(output_error)?;
                    settings.write_row(out, index)?;
                }
                writeln!(out, " detail={error}").map_err(output_error)?;
                continue;
            }
        };
        let replayed = match report.outcome {
            Outcome::Holds => {
                sufficient.get_or_insert(name.as_str());
                sufficient_ordinal.get_or_insert(index);
                None
            }
            Outcome::Violation => Some(if setup.is_err() {
                publication_failed = true;
                ReplayResult::Unstarted
            } else {
                match evidence.recheck(&document, report) {
                    Ok(Some(FairnessTrace { bytes, work })) => {
                        let publication = request.trace_dir.as_ref().map(|directory| {
                            let name = format!("{:02}-{name}.trace.json", index + 1);
                            let path = directory.join(&name);
                            files::publish(&path, &bytes).map(|()| {
                                (
                                    path,
                                    name,
                                    request.json.then(|| crate::result_json::sha256(&bytes)),
                                )
                            })
                        });
                        if publication.as_ref().is_some_and(Result::is_err) {
                            errors = true;
                            publication_failed = true;
                        }
                        ReplayResult::Verified { work, publication }
                    }
                    Ok(None) => ReplayResult::Unstarted,
                    Err(error) => {
                        errors |= error.kind != DiagnosticKind::Cutoff;
                        ReplayResult::Failed(error)
                    }
                }
            }),
            Outcome::Cutoff => {
                partial_comparison = true;
                None
            }
            _ => {
                return Err(crate::args::input(
                    "fairness comparison returned a non-temporal result",
                ));
            }
        };
        if request.json {
            json::row(
                out,
                index,
                name,
                Some(&probe.check),
                setting_summary.as_ref(),
                replayed.as_ref(),
            )?;
        } else {
            let trigger = trigger_status(&probe.check.trigger_coverage);
            write!(
                out,
                "scenario={name} verdict={} work={} triggers={trigger}",
                render::verdict(report.outcome),
                probe.check.work,
            )
            .map_err(output_error)?;
            if let Some(settings) = &setting_summary {
                settings.write_row(out, index)?;
            }
            if let Some(replayed) = replayed {
                replayed.write_text(out)?;
            }
            writeln!(out).map_err(output_error)?;
        }
    }
    for (offset, name) in comparison.unstarted.iter().enumerate() {
        if request.json {
            json::row(
                out,
                comparison.probes.len() + offset,
                name,
                None,
                setting_summary.as_ref(),
                None,
            )?;
            continue;
        }
        write!(out, "scenario={name} verdict=unstarted").map_err(output_error)?;
        if let Some(settings) = &setting_summary {
            write!(out, " triggers=unstarted").map_err(output_error)?;
            settings.write_row(out, comparison.probes.len() + offset)?;
        }
        writeln!(out).map_err(output_error)?;
    }
    let comparison_status = if partial_comparison {
        "partial"
    } else {
        "complete"
    };
    let evidence_status = if publication_failed || evidence.replay_incomplete() {
        "partial"
    } else {
        "complete"
    };
    if request.json {
        json::finish(
            out,
            Some(json::Summary {
                sufficient: sufficient_ordinal.zip(sufficient),
                comparison_status,
                evidence_status: if setup.is_err() {
                    "partial"
                } else {
                    evidence_status
                },
                check_work: comparison.work,
                verified_work: evidence.verified_work(),
            }),
        )?;
    } else {
        writeln!(
        out,
        "sufficient={} comparison={comparison_status} evidence={evidence_status} check_work={} verified_replay_work={} work_limit={limit}",
        sufficient.unwrap_or("-"),
        comparison.work,
        evidence.verified_work(),
    )
    .map_err(output_error)?;
    }
    setup?;
    Ok(if errors {
        2
    } else if partial_comparison || publication_failed || evidence.replay_incomplete() {
        3
    } else {
        u8::from(sufficient.is_none())
    })
}

fn trigger_status(coverage: &TriggerCoverage) -> &'static str {
    match coverage {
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
    }
}

type TracePublication = Result<(PathBuf, String, Option<String>), Diagnostic>;

enum ReplayResult {
    Unstarted,
    Verified {
        work: u64,
        publication: Option<TracePublication>,
    },
    Failed(Diagnostic),
}

impl ReplayResult {
    fn write_text(&self, out: &mut impl Write) -> Result<(), Diagnostic> {
        match self {
            Self::Unstarted => write!(out, " evidence=unstarted"),
            Self::Failed(error) => {
                let status = if error.kind == DiagnosticKind::Cutoff {
                    "cutoff"
                } else {
                    "error"
                };
                write!(out, " evidence={status} detail={error}")
            }
            Self::Verified { publication, .. } => {
                write!(out, " evidence=replayed").map_err(output_error)?;
                match publication {
                    Some(Ok((path, _, _))) => write!(out, " trace={path:?}"),
                    Some(Err(error)) => write!(out, " trace_error={error}"),
                    None => Ok(()),
                }
            }
        }
        .map_err(output_error)
    }
}
