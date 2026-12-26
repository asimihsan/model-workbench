use std::ops::Range;

use model_workbench_core as core;
use model_workbench_syntax::Node;

use crate::bindings::decode;
use crate::elaborate::{Elaboration, Selection, replay_guard_conjunct};
use crate::{DiagnosticKind, ReplayDisablingEdges, Witness};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayGuardReport {
    pub work: u64,
    pub exhausted: bool,
    /// Retained disabling edges that the diagnostic budget did not reach.
    pub unstarted: usize,
    pub edges: Vec<ReplayGuardEdge>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReplayGuardEdge {
    pub rule: usize,
    pub source: usize,
    pub evidence: GuardEvidence,
}

#[derive(Debug, PartialEq, Eq)]
pub enum GuardEvidence {
    FalseGuard {
        span: Option<Range<usize>>,
        excerpt: Option<String>,
    },
    UnchangedUpdate,
    RelationWithoutChangingSuccessor,
    Cutoff,
    Unavailable,
}

pub(super) struct GuardReplay<'a> {
    pub elaboration: &'a Elaboration<'a>,
    pub selected: &'a Selection,
    pub model: &'a core::CheckedTemplate,
    pub constants: &'a [core::Value],
    pub witness: &'a Witness,
}

pub(super) fn diagnose(
    replay: GuardReplay<'_>,
    observed: &core::ReplayFairness,
    disabling_edges: &[ReplayDisablingEdges],
    limit: u64,
) -> ReplayGuardReport {
    let meter = core::Meter::new(Some(limit));
    let mut report = ReplayGuardReport::default();
    let total = disabling_edges
        .iter()
        .map(|row| row.sources.len())
        .sum::<usize>();
    if total == 0 {
        return report;
    }
    'rules: for (rule, (grounded, edges)) in observed.rules.iter().zip(disabling_edges).enumerate()
    {
        for &source in &edges.sources {
            let state = meter
                .charge()
                .map_err(|_| DiagnosticKind::Cutoff)
                .and_then(|()| {
                    decode(
                        &replay.selected.atoms,
                        &replay.selected.variables,
                        &replay.witness.steps[source].destination,
                        &meter,
                    )
                    .map_err(|error| error.kind)
                });
            let observation = state.and_then(|state| {
                replay
                    .model
                    .diagnose_pinned_replay_guard(
                        replay.constants,
                        &state,
                        grounded.action,
                        &grounded.arguments,
                        &meter,
                    )
                    .map_err(|error| match error {
                        core::Diagnostic::WorkLimit => DiagnosticKind::Cutoff,
                        _ => DiagnosticKind::Evaluation,
                    })
            });
            let evidence = match observation {
                Ok(core::ReplayGuard::False { conjunct }) => {
                    report.exhausted = matches!(conjunct, Err(core::Diagnostic::WorkLimit));
                    let whole = replay.elaboration.replay_guard(grounded.action);
                    let localized = whole.and_then(|node| {
                        conjunct
                            .ok()
                            .and_then(|path| replay_guard_conjunct(node, &path))
                    });
                    let guard = localized.or(whole);
                    GuardEvidence::FalseGuard {
                        span: guard.and_then(Node::span),
                        excerpt: guard.and_then(Node::source_text).map(guard_excerpt),
                    }
                }
                Ok(core::ReplayGuard::Unchanged) => GuardEvidence::UnchangedUpdate,
                Ok(core::ReplayGuard::Relation) => GuardEvidence::RelationWithoutChangingSuccessor,
                Err(DiagnosticKind::Cutoff) => {
                    report.exhausted = true;
                    GuardEvidence::Cutoff
                }
                Ok(core::ReplayGuard::Changing) | Err(_) => GuardEvidence::Unavailable,
            };
            report.edges.push(ReplayGuardEdge {
                rule,
                source,
                evidence,
            });
            if report.exhausted {
                break 'rules;
            }
        }
    }
    report.work = meter.work();
    report.unstarted = total - report.edges.len();
    report
}

pub(crate) fn guard_excerpt(source: &str) -> String {
    const LIMIT: usize = 120;
    let mut end = source.len().min(LIMIT);
    while !source.is_char_boundary(end) {
        end -= 1;
    }
    let mut text = source[..end].to_owned();
    if end != source.len() {
        text.push('…');
    }
    text
}
