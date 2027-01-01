mod ad_hoc;
mod batch;
mod behavior_text;
mod diagram;
mod distinguish;
mod distinguish_temporal;
mod json;
mod publication;
mod request;
pub(crate) use distinguish_temporal::verify_report as verify_temporal_report;
pub(crate) use request::Arguments;

use model_workbench::wire::behavior_status;
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::PathBuf,
};

use model_workbench::{
    ContrastAssessment, ContrastMode, ContrastOptions, ContrastOrigin, ContrastReport,
    ContrastSide, ContrastStage, ContrastStatus, Diagnostic, DiagnosticKind, FairnessKind,
    FairnessObligation, LassoAssessment, Outcome, assess_behavior_contrast,
    assess_fairness_contrast_with_options, decode_instance,
};

use crate::{files, output_error, render};

#[derive(Clone)]
pub(crate) struct Request {
    model: PathBuf,
    property: String,
    baseline: String,
    alternative: String,
    additional_alternatives: Vec<String>,
    work_limit: Option<u64>,
    instance: Option<PathBuf>,
    baseline_trace: Option<PathBuf>,
    trace_dir: Option<PathBuf>,
    mode: ContrastMode,
    distinguish: Option<model_workbench::DistinguishingOptions>,
    distinguish_temporal: Option<model_workbench::TemporalDistinguishingOptions>,
    observables: Vec<String>,
    json: bool,
    ad_hoc: bool,
    derived_model: Option<PathBuf>,
    diagram: Option<diagram::Output>,
}

impl Request {
    fn alternatives(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.alternative.as_str())
            .chain(self.additional_alternatives.iter().map(String::as_str))
    }
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    if let Some(limits) = request.distinguish {
        return distinguish::run(out, &request, limits);
    }
    if let Some(limits) = request.distinguish_temporal {
        return distinguish_temporal::run(out, &request, limits);
    }
    if !request.additional_alternatives.is_empty() {
        return batch::run(out, &request);
    }
    let mut source_sha256 = None;
    let mut original_sha256 = None;
    let mut resolved_instance = None;
    let report = execute(
        &request,
        &mut source_sha256,
        &mut original_sha256,
        &mut resolved_instance,
    );
    let publication = publication::save(request.trace_dir.as_deref(), report.as_ref().ok());
    let drawing = diagram::save(request.diagram.as_ref(), report.as_ref().ok());
    if request.json {
        use model_workbench_protocol::contrast::v1::DiagramPublication;
        let diagram = request.diagram.as_ref().map(|_| match &drawing {
            Ok(Some(_)) => DiagramPublication::Saved {},
            Ok(None) => DiagramPublication::Unavailable {},
            Err(error) => DiagramPublication::Failed {
                diagnostic: crate::check::versioned::diagnostic(error),
            },
        });
        let document = json::document(
            &request,
            source_sha256,
            original_sha256,
            resolved_instance.as_ref(),
            report.as_ref(),
            &publication,
            diagram,
        );
        json::write(out, &document)?;
    } else if let Ok(report) = &report {
        render_report(out, report).map_err(output_error)?;
        publication.render(out).map_err(output_error)?;
        if let Ok(Some(path)) = &drawing {
            writeln!(out, "diagram={}", path.display()).map_err(output_error)?;
        } else if request.diagram.is_some() && matches!(&drawing, Ok(None)) {
            writeln!(out, "diagram=unavailable").map_err(output_error)?;
        }
    }
    let status = report?.status;
    if let ContrastStatus::Error(error) = status {
        return Err(error);
    }
    if let Some(error) = publication.error() {
        return Err(error);
    }
    drawing?;
    match status {
        ContrastStatus::Complete => Ok(0),
        ContrastStatus::Cutoff(None) => Ok(3),
        ContrastStatus::Cutoff(Some(error)) | ContrastStatus::Error(error) => Err(error),
    }
}

fn execute(
    request: &Request,
    source_sha256: &mut Option<String>,
    original_sha256: &mut Option<String>,
    resolved_instance: &mut Option<model_workbench::Instance>,
) -> Result<ContrastReport, Diagnostic> {
    let document = ad_hoc::document(request, source_sha256, original_sha256)?;
    let instance = request
        .instance
        .as_deref()
        .map(|path| {
            let bytes = files::instance(path)?;
            decode_instance(&document, &bytes)
        })
        .transpose()?;
    if request.json {
        *resolved_instance = instance.clone();
    }
    let baseline_trace = request
        .baseline_trace
        .as_deref()
        .map(files::trace)
        .transpose()?;
    let assess = match request.mode {
        ContrastMode::Fairness => assess_fairness_contrast_with_options,
        ContrastMode::Behavior => assess_behavior_contrast,
    };
    assess(
        &document,
        &request.property,
        &request.baseline,
        &request.alternative,
        &ContrastOptions {
            work_limit: request.work_limit,
            instance: instance.as_ref(),
            baseline_trace: baseline_trace.as_deref(),
            observables: &request.observables,
        },
    )
}

fn render_report(out: &mut impl Write, report: &ContrastReport) -> io::Result<()> {
    writeln!(
        out,
        "contrast mode={} property={:?} baseline={:?} alternative={:?}",
        report.mode.name(),
        report.property,
        report.baseline.scenario,
        report.alternative.scenario,
    )?;
    if let Some(instance) = &report.instance {
        writeln!(
            out,
            "instance {}",
            render::bindings(instance.bindings.iter())
        )?;
    }
    render_side(out, "baseline", &report.baseline)?;
    for change in &report.binding_changes {
        writeln!(
            out,
            "binding {:?} baseline={} alternative={}",
            change.name, change.baseline, change.alternative
        )?;
    }
    render_changes(out, report)?;
    render_assessment(out, report)?;
    render_side(out, "alternative", &report.alternative)?;
    let status = match &report.status {
        ContrastStatus::Complete => "complete",
        ContrastStatus::Cutoff(_) => "cutoff",
        ContrastStatus::Error(_) => "error",
    };
    let work = if report.stages.iter().any(|stage| stage.charged.is_none()) {
        "work_lower_bound"
    } else {
        "work"
    };
    writeln!(
        out,
        "status={status} {work}={} work_limit={}",
        report.work, report.work_limit
    )?;
    for stage in &report.stages {
        let stage_name = stage_name(stage.stage).as_str();
        if let Some(charged) = stage.charged {
            writeln!(out, "stage={stage_name} work={charged}")?;
        } else {
            writeln!(out, "stage={stage_name} work=unknown")?;
        }
    }
    Ok(())
}

fn stage_name(stage: ContrastStage) -> model_workbench_protocol::contrast::v1::StageName {
    use model_workbench_protocol::contrast::v1::StageName;

    match stage {
        ContrastStage::BaselineCheck => StageName::BaselineCheck,
        ContrastStage::BaselineReplay => StageName::BaselineReplay,
        ContrastStage::BaselineAssumptions => StageName::BaselineAssumptions,
        ContrastStage::AlternativeAssumptions => StageName::AlternativeAssumptions,
        ContrastStage::Assessment => StageName::Assessment,
        ContrastStage::AlternativeCheck => StageName::AlternativeCheck,
        ContrastStage::AlternativeReplay => StageName::AlternativeReplay,
    }
}

fn render_side(out: &mut impl Write, role: &str, side: &ContrastSide) -> io::Result<()> {
    if side.origin == ContrastOrigin::Supplied {
        return if let Some(trace) = &side.trace {
            let replay = trace.replay();
            writeln!(
                out,
                "{role} origin=supplied verdict=violation replay=verified"
            )?;
            render::path(out, &replay.witness, replay.lasso.as_ref())
        } else {
            writeln!(out, "{role} origin=supplied replay=unverified")
        };
    }
    let Some(check) = &side.check else {
        return writeln!(out, "{role} check=unstarted");
    };
    let result = match &check.result {
        Ok(result) => result,
        Err(error) => {
            let status = if error.kind == DiagnosticKind::Cutoff {
                "cutoff"
            } else {
                "error"
            };
            return writeln!(out, "{role} check={status}");
        }
    };
    write!(
        out,
        "{role} verdict={} states={} named_edges={}",
        render::verdict(result.outcome),
        result.stats.states,
        result.stats.named_edges,
    )?;
    if let (Some(expect), Some(judgement)) = (result.expectation, result.judgement()) {
        write!(
            out,
            " expect={} judgement={}",
            render::verdict(expect.outcome()),
            render::judgement(judgement)
        )?;
    }
    if let Some(trace) = &side.trace {
        let replay = trace.replay();
        writeln!(out, " replay=verified")?;
        render::path(out, &replay.witness, replay.lasso.as_ref())
    } else if result.outcome == Outcome::Violation {
        writeln!(out, " replay=unverified")
    } else {
        writeln!(out)
    }
}

fn render_assessment(out: &mut impl Write, report: &ContrastReport) -> io::Result<()> {
    let assessment = match &report.assessment {
        Some(ContrastAssessment::NoBaselineViolation) => {
            return writeln!(out, "assessment=no_baseline_violation");
        }
        Some(ContrastAssessment::Lasso(assessment)) => assessment,
        Some(ContrastAssessment::Behavior(assessment)) => {
            return behavior_text::render(out, report, assessment);
        }
        None => return writeln!(out, "assessment=unknown"),
    };
    let excluded = assessment.rules.iter().any(|rule| rule.rejects);
    writeln!(
        out,
        "assessment={} loop_start={} loop_positions={} grounded_rules={}",
        if excluded { "excluded" } else { "survives" },
        assessment.loop_start,
        assessment.loop_positions,
        assessment.rules.len(),
    )?;
    render_blockers(out, report, assessment)
}

fn render_blockers(
    out: &mut impl Write,
    report: &ContrastReport,
    assessment: &LassoAssessment,
) -> io::Result<()> {
    let inspection = report
        .alternative
        .assumptions
        .as_ref()
        .expect("assessed alternative");
    for evidence in report
        .rule_evidence
        .as_ref()
        .expect("checked grounding evidence")
    {
        let row = &assessment.rules[evidence.first_raw];
        if !row.rejects {
            continue;
        }
        let obligation = &inspection.obligations[evidence.obligation];
        let enabled: Vec<_> = row
            .positions
            .iter()
            .enumerate()
            .filter(|(_, p)| p.enabled)
            .map(|(i, _)| assessment.loop_start + i)
            .collect();
        let disabled: Vec<_> = row
            .positions
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.enabled)
            .map(|(i, _)| assessment.loop_start + i)
            .collect();
        write!(
            out,
            "blocker {} enabled={}/{} occurrences={} enabled_at={enabled:?} disabled_at={disabled:?}",
            rule_text(obligation),
            row.enabled_count,
            assessment.loop_positions,
            row.satisfied_count,
        )?;
        let omitted = assessment.loop_positions - row.positions.len();
        if omitted != 0 {
            write!(
                out,
                " omitted_positions={omitted} first_enabled={:?} first_disabled={:?}",
                row.first_enabled, row.first_disabled
            )?;
        }
        writeln!(out)?;
        for origin in &evidence.origins {
            let group = &inspection.groups[origin.group];
            write!(out, "  origin scenario={:?}", group.declaring_scenario)?;
            if let Some(label) = group.label() {
                write!(out, " label={label:?}")?;
            }
            writeln!(
                out,
                " bytes={}..{} occurrences={}",
                group.span.start, group.span.end, origin.occurrences
            )?;
        }
    }
    Ok(())
}

fn rule_text(obligation: &FairnessObligation) -> String {
    let kind = match obligation.kind {
        FairnessKind::Strong => "strong",
        FairnessKind::Weak => "weak",
    };
    format!(
        "{kind}_fair({}({}))",
        obligation.action,
        render::bindings(obligation.arguments.iter())
    )
}

fn render_changes(out: &mut impl Write, report: &ContrastReport) -> io::Result<()> {
    let Some(changes) = &report.fairness_changes else {
        return Ok(());
    };
    let baseline = &report
        .baseline
        .assumptions
        .as_ref()
        .expect("inspected baseline")
        .obligations;
    let alternative = &report
        .alternative
        .assumptions
        .as_ref()
        .expect("inspected alternative")
        .obligations;
    fn action_key(rule: &FairnessObligation) -> (&str, Vec<&model_workbench::Value>) {
        (
            &rule.action,
            rule.arguments.iter().map(|arg| &arg.value).collect(),
        )
    }
    let mut removed: BTreeMap<_, _> = changes
        .removed
        .iter()
        .map(|&index| (action_key(&baseline[index]), index))
        .collect();
    for &index in &changes.added {
        let after = &alternative[index];
        if let Some(before) = removed.remove(&action_key(after)) {
            writeln!(
                out,
                "assumption_change=strength before={} after={}",
                rule_text(&baseline[before]),
                rule_text(after)
            )?;
        } else {
            writeln!(out, "assumption_change=added rule={}", rule_text(after))?;
        }
    }
    for &index in &changes.removed {
        if removed.contains_key(&action_key(&baseline[index])) {
            writeln!(
                out,
                "assumption_change=removed rule={}",
                rule_text(&baseline[index])
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
