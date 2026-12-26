mod json;
mod publication;

use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
};

use model_workbench::{
    BehaviorAssessment, BehaviorPath, ContrastAssessment, ContrastMode, ContrastOptions,
    ContrastOrigin, ContrastReport, ContrastSide, ContrastStage, ContrastStatus, Diagnostic,
    DiagnosticKind, FairnessKind, FairnessObligation, LassoAssessment, Outcome,
    assess_behavior_contrast, assess_fairness_contrast_with_options, decode_instance,
};

use crate::{args, files, output_error, render, result_json};

pub(crate) struct Request {
    model: PathBuf,
    property: String,
    baseline: String,
    alternative: String,
    work_limit: Option<u64>,
    instance: Option<PathBuf>,
    baseline_trace: Option<PathBuf>,
    trace_dir: Option<PathBuf>,
    mode: ContrastMode,
    json: bool,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut property, mut baseline, mut alternative, mut work_limit) = (None, None, None, None);
    let mut mode = None;
    let mut instance = None;
    let mut baseline_trace = None;
    let mut trace_dir = None;
    let mut json = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--property") if property.is_none() => {
                property = Some(args::text(&mut args, "--property")?);
            }
            Some("--baseline") if baseline.is_none() => {
                baseline = Some(args::text(&mut args, "--baseline")?);
            }
            Some("--alternative") if alternative.is_none() => {
                alternative = Some(args::text(&mut args, "--alternative")?);
            }
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    args::text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| args::input("--work-limit requires an unsigned integer"))?,
                );
            }
            Some("--instance") if instance.is_none() => {
                instance = Some(args::required(&mut args, "--instance")?.into());
            }
            Some("--baseline-trace") if baseline_trace.is_none() => {
                baseline_trace = Some(args::required(&mut args, "--baseline-trace")?.into());
            }
            Some("--trace-dir") if trace_dir.is_none() => {
                trace_dir = Some(args::required(&mut args, "--trace-dir")?.into());
            }
            Some("--json") if !json => json = true,
            Some("--mode") if mode.is_none() => {
                mode = Some(match args::text(&mut args, "--mode")?.as_str() {
                    "fairness" => ContrastMode::Fairness,
                    "behavior" => ContrastMode::Behavior,
                    _ => return Err(args::input("contrast --mode requires fairness or behavior")),
                });
            }
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated contrast option {flag:?}"
                )));
            }
        }
    }
    Ok(Request {
        model,
        property: property.ok_or_else(|| args::input("missing --property"))?,
        baseline: baseline.ok_or_else(|| args::input("missing --baseline"))?,
        alternative: alternative.ok_or_else(|| args::input("missing --alternative"))?,
        work_limit,
        instance,
        baseline_trace,
        trace_dir,
        mode: mode.unwrap_or(ContrastMode::Fairness),
        json,
    })
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut source_sha256 = None;
    let mut resolved_instance = None;
    let report = execute(&request, &mut source_sha256, &mut resolved_instance);
    let publication = publication::save(request.trace_dir.as_deref(), report.as_ref().ok());
    if request.json {
        json::write(
            out,
            &request,
            source_sha256,
            resolved_instance.as_ref(),
            &report,
            &publication,
        )?;
    } else if let Ok(report) = &report {
        render_report(out, report).map_err(output_error)?;
        publication.render(out).map_err(output_error)?;
    }
    let status = report?.status;
    if let ContrastStatus::Error(error) = status {
        return Err(error);
    }
    if let Some(error) = publication.error() {
        return Err(error);
    }
    match status {
        ContrastStatus::Complete => Ok(0),
        ContrastStatus::Cutoff(None) => Ok(3),
        ContrastStatus::Cutoff(Some(error)) | ContrastStatus::Error(error) => Err(error),
    }
}

fn execute(
    request: &Request,
    source_sha256: &mut Option<String>,
    resolved_instance: &mut Option<model_workbench::Instance>,
) -> Result<ContrastReport, Diagnostic> {
    let document = result_json::source(&request.model, request.json.then_some(source_sha256))?;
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
            ..Default::default()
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
        let stage_name = stage_name(stage.stage);
        if let Some(charged) = stage.charged {
            writeln!(out, "stage={stage_name} work={charged}")?;
        } else {
            writeln!(out, "stage={stage_name} work=unknown")?;
        }
    }
    Ok(())
}

fn stage_name(stage: ContrastStage) -> &'static str {
    match stage {
        ContrastStage::BaselineCheck => "baseline_check",
        ContrastStage::BaselineReplay => "baseline_replay",
        ContrastStage::BaselineAssumptions => "baseline_assumptions",
        ContrastStage::AlternativeAssumptions => "alternative_assumptions",
        ContrastStage::Assessment => "assessment",
        ContrastStage::AlternativeCheck => "alternative_check",
        ContrastStage::AlternativeReplay => "alternative_replay",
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
            return render_behavior(out, report, assessment);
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

fn render_behavior(
    out: &mut impl Write,
    report: &ContrastReport,
    assessment: &BehaviorAssessment,
) -> io::Result<()> {
    let (path, disposition) = behavior_status(assessment);
    writeln!(
        out,
        "assessment={} path={path} completed_steps={}",
        disposition.unwrap_or("unknown"),
        assessment.completed_steps
    )?;
    if let BehaviorPath::Blocked(block) = &assessment.path {
        writeln!(
            out,
            "blocked call={} source_state={} action={}({})",
            block.call,
            block.source_state,
            block.action,
            render::bindings(block.arguments.iter())
        )?;
    }
    if let Some(difference) = &assessment.first_difference {
        writeln!(
            out,
            "first_difference state={} changed={} omitted={}",
            difference.state, difference.total_changed, difference.omitted
        )?;
        for change in &difference.changes {
            writeln!(
                out,
                "  variable {:?} baseline={} alternative={}",
                change.name, change.baseline, change.alternative
            )?;
        }
        for name in &difference.omitted_names {
            writeln!(out, "  variable {name:?} values=omitted")?;
        }
    }
    if let Some(difference) = &assessment.first_truth_difference {
        writeln!(
            out,
            "first_truth_difference state={} baseline={} alternative={}",
            difference.state, difference.baseline, difference.alternative
        )?;
    }
    if let Some(state) = assessment.first_false {
        writeln!(out, "alternative_first_false state={state}")?;
    }
    if let (Some(baseline), Some(alternative)) = (
        assessment.final_baseline_truth,
        assessment.final_alternative_truth,
    ) {
        writeln!(
            out,
            "final_truth baseline={baseline} alternative={alternative}"
        )?;
    }
    if let Some(loop_) = &assessment.temporal {
        writeln!(
            out,
            "loop start={} positions={} closed={} trigger={} trigger_truth={} first_response={}",
            loop_.start,
            loop_.positions,
            loop_
                .closed
                .map_or("unknown", |closed| if closed { "true" } else { "false" }),
            loop_.trigger,
            loop_
                .trigger_truth
                .map_or("unknown", |truth| if truth { "true" } else { "false" }),
            loop_
                .first_response
                .map_or_else(|| "none_observed".into(), |state| state.to_string()),
        )?;
        if let Some(difference) = &loop_.closure_difference {
            writeln!(
                out,
                "closure_difference entry_state={} closing_state={} changed={} omitted={}",
                loop_.start, difference.state, difference.total_changed, difference.omitted
            )?;
            for change in &difference.changes {
                writeln!(
                    out,
                    "  variable {:?} entry={} end={}",
                    change.name, change.baseline, change.alternative
                )?;
            }
            for name in &difference.omitted_names {
                writeln!(out, "  variable {name:?} values=omitted")?;
            }
        }
        if let Some(fairness) = &loop_.fairness {
            render_blockers(out, report, fairness)?;
        }
    }
    Ok(())
}

fn behavior_status(assessment: &BehaviorAssessment) -> (&'static str, Option<&'static str>) {
    let path = match assessment.path {
        BehaviorPath::Unfinished => "unfinished",
        BehaviorPath::Completed => "completed",
        BehaviorPath::InitialRejected => "initial_rejected",
        BehaviorPath::Blocked(_) => "blocked",
    };
    (path, assessment.disposition())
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
mod tests {
    use super::*;
    use model_workbench::{ObservedCheck, TriggerCoverage};

    #[test]
    fn result_diagnostics_distinguish_cutoff_from_error() {
        for (kind, line) in [
            (
                DiagnosticKind::Cutoff,
                b"baseline check=cutoff\n".as_slice(),
            ),
            (
                DiagnosticKind::Evaluation,
                b"baseline check=error\n".as_slice(),
            ),
        ] {
            let side = ContrastSide {
                scenario: "A".into(),
                origin: ContrastOrigin::Generated,
                check: Some(ObservedCheck {
                    result: Err(Diagnostic {
                        kind,
                        message: "example diagnostic".into(),
                        span: None,
                    }),
                    trigger_coverage: TriggerCoverage::NotStarted,
                    work: 1,
                }),
                trace: None,
                assumptions: None,
            };
            let mut out = Vec::new();
            render_side(&mut out, "baseline", &side).unwrap();
            assert_eq!(out, line);
        }
    }
}
