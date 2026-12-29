mod map_delta;

use std::io::{self, Write};

use model_workbench::{Binding, CheckReport, Lasso, Outcome, ReplayReport, SelectionInfo, Witness};

pub(crate) fn check(out: &mut impl Write, report: &CheckReport) -> io::Result<()> {
    selection(out, &report.selection)?;
    let engine = match report.engine {
        model_workbench::GenerationEngine::Generic => "generic",
        model_workbench::GenerationEngine::Structured => "structured",
        model_workbench::GenerationEngine::Pinned => "pinned",
    };
    let coverage = match report.coverage {
        model_workbench::Coverage::Labeled => "labeled",
        model_workbench::Coverage::Representatives => "representatives",
        model_workbench::Coverage::Projected => "projected",
    };
    writeln!(out, "generation={engine} coverage={coverage}")?;
    let execution = match report.execution.mode {
        model_workbench::ExecutionMode::Auto => "auto",
        model_workbench::ExecutionMode::Enumerate => "enumerate",
    };
    writeln!(
        out,
        "execution={execution} direct_initialization={} direct_actions={}",
        report.execution.direct_initialization, report.execution.direct_actions
    )?;
    initialization(out, report, false)?;
    let outcome = verdict(report.outcome);
    writeln!(
        out,
        "verdict={outcome} work={} states={} named_edges={}",
        report.stats.work, report.stats.states, report.stats.named_edges
    )?;
    writeln!(
        out,
        "structural_work={} transition_work={} candidates_started={} admissible_instances={}",
        report.stats.structural_work,
        report.stats.transition_work,
        report.stats.candidates_started,
        report.stats.admissible_instances,
    )?;
    if let Some(instance) = &report.instance
        && (report.outcome == Outcome::InstanceFound
            || instance.bindings != report.selection.bindings)
    {
        writeln!(out, "instance {}", bindings(instance.bindings.iter()))?;
    }
    if let Some(witness) = &report.witness {
        path(out, witness, report.lasso.as_ref())?;
    }
    Ok(())
}

fn initialization(out: &mut impl Write, report: &CheckReport, inline: bool) -> io::Result<()> {
    if let Some(count) = report.initialization_cutoff {
        let prefix = if inline { " " } else { "" };
        write!(
            out,
            "{prefix}phase=initialization initial_states_complete=false stored_initial_states={count} active_instance_named_edges=0"
        )?;
        if !inline {
            writeln!(out)?;
        }
    }
    if let Some(fallback) = report.initialization_fallback {
        use model_workbench::InitializationFallback;
        let (key, reason) = match fallback {
            InitializationFallback::RequestedEnumeration => {
                ("requested_enumeration", "enumeration requested")
            }
            InitializationFallback::UnprovenTotality => (
                "unproven_totality",
                "initializer totality could not be certified",
            ),
            InitializationFallback::UncertifiedDefinitions => (
                "uncertified_definitions",
                "initializer lacks certified direct definitions",
            ),
        };
        if inline {
            write!(out, " initialization_fallback={key}")?;
        } else {
            writeln!(out, "initialization fallback: {reason}")?;
        }
    }
    Ok(())
}

fn cutoff_details(out: &mut impl Write, report: &CheckReport) -> io::Result<()> {
    if report.outcome == Outcome::Cutoff {
        initialization(out, report, true)?;
    }
    Ok(())
}

pub(crate) fn cutoff_progress(
    out: &mut impl Write,
    snapshot: Option<&model_workbench::CutoffProgress>,
) -> io::Result<()> {
    let snapshot = match snapshot {
        Some(model_workbench::CutoffProgress::Invariant(snapshot)) => snapshot,
        Some(model_workbench::CutoffProgress::Temporal(phase)) => {
            return writeln!(
                out,
                "progress=temporal-cutoff phase={} graph_complete={}",
                temporal_phase(*phase),
                phase.graph_complete()
            );
        }
        None => return writeln!(out, "progress=unavailable"),
    };
    writeln!(
        out,
        "progress=invariant-cutoff completed_instances={}",
        snapshot.completed_instances
    )?;
    let Some(active) = &snapshot.active else {
        return writeln!(out, "active_instance=none");
    };
    writeln!(
        out,
        "initial_states_complete={} discovered={} predicate_checked={} fully_expanded={} waiting={}",
        active.initial_states_complete,
        active.discovered,
        active.predicate_checked,
        active.fully_expanded,
        active.waiting
    )?;
    if let Some(source) = &active.partial_source {
        writeln!(
            out,
            "partial_source={} depth={}",
            source.ordinal, source.depth
        )?;
    }
    if let Some(layer) = active.recent_checked_layers.last() {
        writeln!(out, "active_instance_checked_through_depth={}", layer.depth)?;
    }
    for layer in &active.recent_checked_layers {
        writeln!(
            out,
            "checked_layer depth={} states={}",
            layer.depth, layer.states
        )?;
    }
    Ok(())
}

pub(crate) fn temporal_phase(phase: model_workbench::TemporalCutoffPhase) -> &'static str {
    use model_workbench::TemporalCutoffPhase;
    match phase {
        TemporalCutoffPhase::GraphConstruction => "graph-construction",
        TemporalCutoffPhase::Fairness => "fairness",
        TemporalCutoffPhase::ResponseScan => "response-scan",
        TemporalCutoffPhase::SuffixReachability => "suffix-reachability",
        TemporalCutoffPhase::FairScc => "fair-scc",
        TemporalCutoffPhase::Witness => "witness",
    }
}

/// The verdict word the report prints.
pub(crate) fn verdict(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Holds => "holds",
        Outcome::Found => "found",
        Outcome::Violation => "violation",
        Outcome::Unreachable => "unreachable",
        Outcome::InstanceFound => "instance-found",
        Outcome::InstanceNotFound => "instance-not-found",
        Outcome::Cutoff => "cutoff",
    }
}

pub(crate) fn judgement(judgement: model_workbench::Judgement) -> &'static str {
    match judgement {
        model_workbench::Judgement::Met => "met",
        model_workbench::Judgement::Unmet => "unmet",
        model_workbench::Judgement::Unresolved => "unresolved",
    }
}

pub(crate) fn verdict_row(
    out: &mut impl Write,
    label: &str,
    report: &CheckReport,
    publication_error: bool,
) -> io::Result<()> {
    write!(
        out,
        "verdict={} {label} work={} states={}",
        verdict(report.outcome),
        report.stats.work,
        report.stats.states,
    )?;
    cutoff_details(out, report)?;
    if let (Some(expectation), Some(judged)) = (report.expectation, report.judgement()) {
        write!(
            out,
            " expect={} judgement={}",
            verdict(expectation.outcome()),
            judgement(judged),
        )?;
    }
    if publication_error {
        write!(out, " publication=error")?;
    }
    writeln!(out)
}

pub(crate) fn check_summary(
    out: &mut impl Write,
    label: &str,
    report: &CheckReport,
    publication_error: bool,
) -> io::Result<()> {
    let word = if publication_error {
        "error"
    } else {
        crate::exit::Status::of(report).word()
    };
    let expect = report
        .expectation
        .map_or("none", |item| verdict(item.outcome()));
    write!(
        out,
        "{word:<10} {label} verdict={} expect={expect} work={} states={}",
        verdict(report.outcome),
        report.stats.work,
        report.stats.states,
    )?;
    cutoff_details(out, report)?;
    writeln!(out)
}

/// A declared query as it is written in the model, without its `expect` clause.
pub(crate) fn query(query: &model_workbench::QueryDescription) -> String {
    format!(
        "{} {} in {}",
        query.kind.keyword(),
        query.property,
        query.scenario
    )
}

pub(crate) fn replay(out: &mut impl Write, report: &ReplayReport) -> io::Result<()> {
    selection(out, &report.selection)?;
    writeln!(out, "verdict=valid-replay work={}", report.work)?;
    if report.instance.bindings != report.selection.bindings {
        writeln!(
            out,
            "instance {}",
            bindings(report.instance.bindings.iter())
        )?;
    }
    write_path(out, &report.witness, report.lasso.as_ref(), true)
}

pub(crate) fn replay_fairness(
    out: &mut impl Write,
    witness: &Witness,
    fairness: Option<&model_workbench::ReplayFairness>,
    disabling_edges: &[model_workbench::ReplayDisablingEdges],
) -> io::Result<()> {
    use model_workbench::{FairnessKind, ReplayFairnessReason};

    let Some(explanation) = fairness else {
        return writeln!(out, "fairness=not-applicable");
    };
    writeln!(
        out,
        "fairness-loop start-state={} positions={} shown-positions={} positions-truncated={} grounded-rules={} shown-rules={} rules-truncated={}",
        explanation.loop_start,
        explanation.loop_positions,
        explanation.shown_positions,
        explanation.shown_positions < explanation.loop_positions,
        explanation.grounded_rules,
        explanation.rules.len(),
        explanation.rules.len() < explanation.grounded_rules,
    )?;
    for (row, disabling) in explanation.rules.iter().zip(disabling_edges) {
        let kind = match row.kind {
            FairnessKind::Weak => "weak",
            FairnessKind::Strong => "strong",
        };
        let reason = match row.reason {
            ReplayFairnessReason::SatisfyingStatePair => "satisfying-state-pair",
            ReplayFairnessReason::WeakNotContinuouslyEnabled => "not-continuously-enabled",
            ReplayFairnessReason::StrongNeverEnabledInLoop => "never-enabled-in-loop",
        };
        writeln!(
            out,
            "fairness-rule={} kind={kind} action={}({}) enabled={} satisfied={} reason={reason}",
            row.rule,
            row.action,
            bindings(row.arguments.iter()),
            row.enabled_count,
            row.satisfied_count,
        )?;
        for (label, enabled) in [("enabled-at", true), ("disabled-at", false)] {
            let positions = row
                .positions
                .iter()
                .enumerate()
                .filter(|(_, item)| item.enabled == enabled)
                .map(|(offset, _)| (explanation.loop_start + offset).to_string())
                .collect::<Vec<_>>()
                .join(",");
            writeln!(out, "  {label}=[{positions}]")?;
        }
        writeln!(
            out,
            "  disabling-edges={} shown={} truncated={}",
            disabling.count,
            disabling.sources.len(),
            disabling.sources.len() < disabling.count,
        )?;
        for &source in &disabling.sources {
            let step = source + 1;
            let destination = if step == witness.steps.len() {
                explanation.loop_start
            } else {
                step
            };
            writeln!(
                out,
                "  disabled-by source-state={source} destination-state={destination} step={step} displayed-action={}",
                witness.steps[source].action,
            )?;
        }
        for (offset, item) in row.positions.iter().enumerate() {
            if item.satisfies {
                let source = explanation.loop_start + offset;
                writeln!(
                    out,
                    "  satisfying-pair source-state={source} step={} displayed-action={}",
                    source + 1,
                    witness.steps[source].action,
                )?;
            }
        }
    }
    Ok(())
}

pub(crate) fn replay_guards(
    out: &mut impl Write,
    guards: &model_workbench::ReplayGuardReport,
) -> io::Result<()> {
    use model_workbench::GuardEvidence;

    writeln!(
        out,
        "fairness-guards work={} exhausted={} unstarted={}",
        guards.work, guards.exhausted, guards.unstarted,
    )?;
    for edge in &guards.edges {
        write!(out, "  guard-rule={} step={} ", edge.rule, edge.source + 1,)?;
        match &edge.evidence {
            GuardEvidence::FalseGuard { span, excerpt } => {
                write!(out, "status=false")?;
                if let Some(span) = span {
                    write!(out, " bytes={}..{}", span.start, span.end)?;
                }
                if let Some(excerpt) = excerpt {
                    write!(out, " expression={excerpt:?}")?;
                }
                writeln!(out)?;
            }
            GuardEvidence::UnchangedUpdate => writeln!(out, "status=unchanged-update")?,
            GuardEvidence::RelationWithoutChangingSuccessor => {
                writeln!(out, "status=relation-without-changing-successor")?;
            }
            GuardEvidence::Cutoff => writeln!(out, "status=cutoff")?,
            GuardEvidence::Unavailable => writeln!(out, "status=unavailable")?,
        }
    }
    Ok(())
}

pub(crate) fn selection(out: &mut impl Write, info: &SelectionInfo) -> io::Result<()> {
    writeln!(
        out,
        "model={} scenario={} property={}",
        info.model, info.scenario, info.property
    )?;
    for (sort, atoms) in &info.scope {
        writeln!(out, "scope {sort} = {{{}}}", atoms.join(", "))?;
    }
    if !info.bindings.is_empty() {
        writeln!(out, "bindings {}", bindings(info.bindings.iter()))?;
    }
    Ok(())
}

pub(crate) fn path(
    out: &mut impl Write,
    witness: &Witness,
    lasso: Option<&Lasso>,
) -> io::Result<()> {
    write_path(out, witness, lasso, false)
}

fn write_path(
    out: &mut impl Write,
    witness: &Witness,
    lasso: Option<&Lasso>,
    map_entries: bool,
) -> io::Result<()> {
    if let Some(lasso) = lasso {
        writeln!(
            out,
            "lasso trigger={} loop_start={} grounding={}",
            lasso.trigger,
            lasso.loop_start,
            bindings(lasso.grounding.iter())
        )?;
    }
    writeln!(out, "initial {}", bindings(witness.initial.iter()))?;
    let mut previous = &witness.initial;
    for (index, step) in witness.steps.iter().enumerate() {
        if let Some(lasso) = lasso {
            if index == lasso.trigger as usize {
                writeln!(out, "trigger at state {index}")?;
            }
            if index == lasso.loop_start as usize {
                writeln!(out, "loop starts at state {index}")?;
            }
        }
        let arguments = bindings(step.arguments.iter());
        let changes = if map_entries {
            map_delta::changes(step.changes(previous).map(|binding| {
                let before = model_workbench_protocol::state_field(previous, &binding.name);
                (binding.name.as_str(), before, &binding.value)
            }))
        } else {
            bindings(step.changes(previous))
        };
        if changes.is_empty() {
            writeln!(
                out,
                "{}. {}({arguments}) [unchanged]",
                index + 1,
                step.action
            )?;
        } else {
            writeln!(
                out,
                "{}. {}({arguments}) -> {changes}",
                index + 1,
                step.action
            )?;
        }
        previous = &step.destination;
    }
    Ok(())
}

pub(crate) fn bindings<'a>(values: impl Iterator<Item = &'a Binding>) -> String {
    values
        .map(|binding| format!("{}={}", binding.name, binding.value))
        .collect::<Vec<_>>()
        .join(", ")
}
