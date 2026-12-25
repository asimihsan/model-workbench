//! Report exact results for selected, source-bound fairness settings.

mod relaxation;

use std::{io::Write, path::PathBuf};

use model_workbench::{
    CheckOptions, CheckReport, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document,
    FAIRNESS_AXIS_LIMIT, FairnessMinimality, FairnessSetting, Outcome, TriggerCoverage,
    compare_fairness, compare_fairness_minimality, compare_fairness_minimality_reusing_graph,
    compare_fairness_reusing_graph, decode_instance, encode_trace, replay,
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
    fn write_row(&self, out: &mut impl Write, index: usize) -> Result<(), Diagnostic> {
        let (label, predecessor) = match self.minimality[index] {
            FairnessMinimality::Minimal => ("minimal_among_listed", None),
            FairnessMinimality::Dominated { predecessor } => ("dominated", Some(predecessor)),
            FairnessMinimality::UnresolvedPredecessor { predecessor } => {
                ("unresolved_predecessor", Some(predecessor))
            }
            FairnessMinimality::Violates => ("violates", None),
            FairnessMinimality::Unresolved => ("unresolved", None),
        };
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
    let document = files::source(&request.model)?;
    let instance = request
        .instance
        .as_deref()
        .map(|path| decode_instance(&document, &files::instance(path)?))
        .transpose()?;
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let options = CheckOptions {
        work_limit: Some(limit),
        ..Default::default()
    };
    let property = &request.property;
    let instance = instance.as_ref();
    let (comparison, setting_summary) = match &request.scope {
        Scope::Scenarios(scenarios) => {
            let scenarios: Vec<_> = scenarios.iter().map(String::as_str).collect();
            let comparison = if request.reuse_graph {
                compare_fairness_reusing_graph(&document, property, &scenarios, instance, &options)?
                    .0
            } else {
                compare_fairness(&document, property, &scenarios, instance, &options)?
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
                    &document, property, &points, instance, &options,
                )?
                .0
            } else {
                compare_fairness_minimality(&document, property, &points, instance, &options)?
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
    if let Some(directory) = &request.trace_dir {
        std::fs::create_dir_all(directory).map_err(|error| {
            crate::args::input(format!("cannot create {}: {error}", directory.display()))
        })?;
    }
    if setting_summary.is_some() {
        writeln!(out, "order=caller_coordinates universe=listed").map_err(output_error)?;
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
    for (offset, name) in comparison.unstarted.iter().enumerate() {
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
