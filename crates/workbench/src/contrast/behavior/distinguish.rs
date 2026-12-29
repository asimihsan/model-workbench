//! First-failure search over two deterministic transition systems.
//! The queue contains only safe baseline prefixes. A live alternative
//! has never violated the invariant. A blocked one stays blocked forever.
use std::{collections::HashSet, ops::ControlFlow, rc::Rc};

use super::super::inconsistent;
use super::{BehaviorPath, Selection, fixed, invariant, preflight, stage_error, unsupported};
use crate::{
    ContrastAssessment, ContrastOptions, ContrastReport, ContrastStatus, Diagnostic,
    DiagnosticKind, Document, assess_behavior_contrast, trace::encode_projected_trace,
};
use model_workbench_core as core;

#[derive(Clone, Copy, Debug)]
pub struct DistinguishingOptions {
    /// Shared across both executions, witness verification and independent checking.
    pub work_limit: u64,
    /// Maximum number of retained safe pairs, including the start.
    pub pair_limit: usize,
    /// Logical value nodes retained in pairs and predecessor arguments.
    pub value_limit: usize,
}

impl Default for DistinguishingOptions {
    fn default() -> Self {
        Self {
            work_limit: crate::DEFAULT_WORK_LIMIT,
            pair_limit: 100_000,
            value_limit: 1_000_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulePhase {
    Initialization,
    Expansion,
    Retention,
    Evidence,
    Verification,
}

#[derive(Debug)]
pub enum ScheduleFinding {
    /// Shortest first-failure schedule. The independent alternative check
    /// can still be incomplete. Inspect its own status before relying on it.
    Distinguished(Box<ContrastReport>),
    /// No such schedule in the complete reachable product.
    Exhausted,
    Cutoff(SchedulePhase),
}

#[derive(Debug)]
pub struct DistinguishingReport {
    pub source_sha256: String,
    pub baseline: String,
    pub alternative: String,
    pub property: String,
    pub limits: DistinguishingOptions,
    pub pairs: usize,
    pub retained_values: usize,
    /// Named baseline transitions examined from retained pairs.
    pub edges: u64,
    /// First failures also violating the alternative at the same step.
    pub shared_failures: u64,
    pub search_work: u64,
    /// Includes replay, alternative assessment and the independent check.
    /// A failed unmetered replay reserves its entire remaining allowance.
    pub verification_charge: u64,
    pub finding: ScheduleFinding,
}

#[derive(Hash, PartialEq, Eq)]
struct Pair {
    baseline: core::State,
    // None means that the alternative blocked a call on this prefix.
    alternative: Option<core::State>,
}

struct Node {
    pair: Rc<Pair>,
    parent: Option<(usize, core::GroundedUpdate, std::sync::Arc<str>)>,
    depth: usize,
    blocked: Option<usize>,
}

struct Search<'a> {
    meter: &'a core::Meter,
    phase: SchedulePhase,
    report: &'a mut DistinguishingReport,
    queue: Vec<Node>,
    seen: HashSet<Rc<Pair>>,
}

struct Candidate {
    witness: core::Witness,
    blocked: Option<usize>,
}

/// Seek a shortest schedule whose first baseline failure the alternative
/// blocks or executes safely. Requires fixed bindings, a unique shared
/// initial state, guarded updates and a declared state invariant.
/// Elaboration and serialization are outside logical evaluation work.
pub fn find_distinguishing_schedule(
    document: &Document,
    property: &str,
    baseline: &str,
    alternative: &str,
    limits: DistinguishingOptions,
) -> Result<DistinguishingReport, Diagnostic> {
    let plan = preflight(
        document,
        property,
        baseline,
        alternative,
        &ContrastOptions::default(),
    )?;
    if plan.temporal {
        return Err(unsupported(
            "distinguishing search requires a state invariant",
        ));
    }
    let a = plan
        .elaboration
        .select(baseline, property, Default::default())?;
    let b = plan
        .elaboration
        .select(alternative, property, Default::default())?;
    let mut report = DistinguishingReport {
        source_sha256: document.source_sha256().to_owned(),
        baseline: baseline.into(),
        alternative: alternative.into(),
        property: property.into(),
        limits,
        pairs: 0,
        retained_values: 0,
        edges: 0,
        shared_failures: 0,
        search_work: 0,
        verification_charge: 0,
        finding: ScheduleFinding::Cutoff(SchedulePhase::Initialization),
    };
    let meter = core::Meter::new(Some(limits.work_limit));
    let mut search = Search {
        meter: &meter,
        phase: SchedulePhase::Initialization,
        report: &mut report,
        queue: vec![],
        seen: HashSet::new(),
    };
    let result = search.explore(&a, &b);
    let phase = search.phase;
    let work = search.meter.work();
    drop(search);
    report.search_work = work;
    let candidate = match result {
        Ok(None) => {
            report.finding = ScheduleFinding::Exhausted;
            return Ok(report);
        }
        Ok(Some(candidate)) => candidate,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            report.finding = ScheduleFinding::Cutoff(phase);
            return Ok(report);
        }
        Err(error) => return Err(error),
    };
    let trace = match encode_projected_trace(
        document.source_sha256(),
        baseline,
        property,
        &a,
        &candidate.witness,
    ) {
        Ok(bytes) => bytes,
        Err(error) if error.kind == DiagnosticKind::Cutoff => {
            report.finding = ScheduleFinding::Cutoff(SchedulePhase::Evidence);
            return Ok(report);
        }
        Err(error) => return Err(error),
    };
    let remaining = limits.work_limit - work;
    let checked = assess_behavior_contrast(
        document,
        property,
        baseline,
        alternative,
        &ContrastOptions {
            baseline_trace: Some(&trace),
            work_limit: Some(remaining),
            ..Default::default()
        },
    )?;
    report.verification_charge = if checked.stages.iter().any(|s| s.charged.is_none()) {
        remaining
    } else {
        checked.work
    };
    // A diagnostic from the independent full check does not invalidate
    // the already verified prefix. Never suppress a replay or consistency error.
    if let ContrastStatus::Error(error) = &checked.status
        && !(error.kind == DiagnosticKind::Evaluation
            && checked
                .alternative
                .check
                .as_ref()
                .is_some_and(|check| check.result.is_err()))
    {
        return Err(error.clone());
    }
    // Projection records a final path only after every required call
    // has been assessed. The last unit may pay for that assessment,
    // leaving no allowance even to start the independent full check.
    let Some(ContrastAssessment::Behavior(assessment)) = &checked.assessment else {
        if matches!(checked.status, ContrastStatus::Cutoff(_)) {
            report.finding = ScheduleFinding::Cutoff(SchedulePhase::Verification);
            return Ok(report);
        }
        return Err(inconsistent("missing paired replay"));
    };
    if matches!(assessment.path, BehaviorPath::Unfinished)
        && matches!(checked.status, ContrastStatus::Cutoff(_))
    {
        report.finding = ScheduleFinding::Cutoff(SchedulePhase::Verification);
        return Ok(report);
    }
    let agrees = match &assessment.path {
        BehaviorPath::Completed => {
            candidate.blocked.is_none()
                && assessment.completed_steps == candidate.witness.edges.len()
        }
        BehaviorPath::Blocked(at) => candidate.blocked == Some(at.call),
        _ => false,
    };
    if !agrees
        || assessment.first_false.is_some()
        || assessment.final_alternative_truth != Some(true)
    {
        return Err(inconsistent(
            "independent schedule assessment disagrees with paired search",
        ));
    }
    report.finding = ScheduleFinding::Distinguished(Box::new(checked));
    Ok(report)
}

impl Search<'_> {
    fn explore(&mut self, a: &Selection, b: &Selection) -> Result<Option<Candidate>, Diagnostic> {
        let (ma, qa) = invariant(a)?;
        let (mb, qb) = invariant(b)?;
        if !ma.only_guarded_updates() || !mb.only_guarded_updates() {
            return Err(unsupported(
                "distinguishing search requires guarded updates for every action",
            ));
        }
        let pa = fixed(a);
        let pb = fixed(b);
        let left = ma
            .pinned_execution(qa, &pa, self.meter)
            .map_err(|e| stage_error(e, self.meter))?;
        let right = mb
            .pinned_execution(qb, &pb, self.meter)
            .map_err(|e| stage_error(e, self.meter))?;
        let start = |side: &core::PinnedExecution<'_>, name: &str| match side
            .unique_initial(self.meter)
            .map_err(|e| stage_error(e, self.meter))?
        {
            core::StateChoice::Unique(state) => Ok(state),
            core::StateChoice::None => Err(Diagnostic::new(
                DiagnosticKind::NoInitialState,
                format!("{name} has no initial state"),
            )),
            core::StateChoice::Ambiguous => {
                Err(unsupported(format!("{name} has multiple initial states")))
            }
        };
        let initial = start(&left, "baseline")?;
        let other = start(&right, "alternative")?;
        if initial != other {
            return Err(unsupported("scenarios have different initial states"));
        }
        for (name, side) in [("baseline", &left), ("alternative", &right)] {
            if !side
                .evaluate(&initial, self.meter)
                .map_err(|e| stage_error(e, self.meter))?
            {
                return Err(unsupported(format!(
                    "{name} violates the invariant initially"
                )));
            }
        }
        self.admit(Node {
            pair: Rc::new(Pair {
                baseline: initial,
                alternative: Some(other),
            }),
            parent: None,
            depth: 0,
            blocked: None,
        })?;
        let mut index = 0;
        while index < self.queue.len() {
            let pair = self.queue[index].pair.clone();
            self.phase = SchedulePhase::Expansion;
            let result = left
                .visit_enabled_edges(&pair.baseline, self.meter, |edge| {
                    match self.step(index, edge, &left, &right) {
                        Ok(None) => ControlFlow::Continue(()),
                        result => ControlFlow::Break(result),
                    }
                })
                .map_err(|e| stage_error(e, self.meter))?;
            if let ControlFlow::Break(found) = result {
                return found;
            }
            index += 1;
        }
        Ok(None)
    }

    fn admit(&mut self, node: Node) -> Result<(), Diagnostic> {
        self.phase = SchedulePhase::Retention;
        if !self.seen.contains(&node.pair) {
            let mut remaining = self.report.limits.value_limit - self.report.retained_values;
            let cutoff =
                || Diagnostic::new(DiagnosticKind::Cutoff, "paired search retention exhausted");
            if self.queue.len() >= self.report.limits.pair_limit {
                return Err(cutoff());
            }
            let args = node.parent.iter().flat_map(|(_, c, _)| &c.bindings);
            for value in node
                .pair
                .baseline
                .iter()
                .chain(node.pair.alternative.iter().flatten())
                .chain(args)
            {
                let nodes = value.logical_nodes().map_err(|_| cutoff())?;
                remaining = remaining.checked_sub(nodes).ok_or_else(cutoff)?;
            }
            self.report.retained_values = self.report.limits.value_limit - remaining;
            self.seen.insert(node.pair.clone());
            self.queue.push(node);
            self.report.pairs = self.queue.len();
        }
        self.phase = SchedulePhase::Expansion;
        Ok(())
    }

    fn step(
        &mut self,
        index: usize,
        edge: core::Edge,
        left: &core::PinnedExecution<'_>,
        right: &core::PinnedExecution<'_>,
    ) -> Result<Option<Candidate>, Diagnostic> {
        self.report.edges += 1;
        let node = &self.queue[index];
        let depth = node.depth + 1;
        let call = core::GroundedUpdate {
            action: edge.action,
            bindings: edge.bindings,
        };
        let safe = left
            .evaluate(&edge.target, self.meter)
            .map_err(|e| stage_error(e, self.meter))?;
        let mut blocked = node.blocked;
        let alternative = if let Some(state) = &node.pair.alternative {
            let next = right
                .grounded_destination(state, &call, self.meter)
                .map_err(|err| match err {
                    core::GroundedStepError::InvalidCall => {
                        inconsistent("incompatible grounded call")
                    }
                    core::GroundedStepError::Evaluation(e) => stage_error(e, self.meter),
                })?;
            match next {
                core::StateChoice::None => {
                    blocked = Some(depth);
                    None
                }
                core::StateChoice::Ambiguous => {
                    return Err(inconsistent("ambiguous guarded update"));
                }
                core::StateChoice::Unique(target) => {
                    if !right
                        .evaluate(&target, self.meter)
                        .map_err(|e| stage_error(e, self.meter))?
                    {
                        if !safe {
                            self.report.shared_failures += 1;
                        }
                        // No extension can undo a violation earlier in this history.
                        return Ok(None);
                    }
                    Some(target)
                }
            }
        } else {
            None
        };
        if safe {
            self.admit(Node {
                pair: Rc::new(Pair {
                    baseline: edge.target,
                    alternative,
                }),
                parent: Some((index, call, edge.name)),
                depth,
                blocked,
            })?;
            return Ok(None);
        }
        let mut edges = vec![core::Edge {
            action: call.action,
            name: edge.name,
            bindings: call.bindings,
            target: edge.target,
        }];
        let mut current = index;
        while let Some((parent, prior, name)) = &self.queue[current].parent {
            edges.push(core::Edge {
                action: prior.action,
                name: name.clone(),
                bindings: prior.bindings.clone(),
                target: self.queue[current].pair.baseline.clone(),
            });
            current = *parent;
        }
        edges.reverse();
        Ok(Some(Candidate {
            witness: core::Witness {
                initial: self.queue[0].pair.baseline.clone(),
                edges,
            },
            blocked,
        }))
    }
}
