//! Both views require the original model and a complete successful replay.
use super::{Session, selection};
use crate::{
    Diagnostic, DiagnosticKind, MermaidOptions, ReplayOptions, WitnessDiagramInput, WitnessEnding,
};
use model_workbench_protocol::replay_fairness::{
    Disabling, DisablingRow, Explanation, Position, Rule,
};
use model_workbench_protocol::replay_guards::{Edge, Evidence, Guards, Version};
use model_workbench_protocol::{WorkUnits, diagram::Diagram};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::fmt::{self, Write};

const MAX_BYTES: usize = 48 * 1024;

impl Session {
    /// Check that the returned execution matches the supplied artifact.
    /// Strict replay separately establishes its validity against the model.
    pub fn matches_replay_evidence(&mut self, source: &str, trace: &str, report: &str) -> bool {
        if trace.len() > crate::trace::TRACE_BYTE_LIMIT || report.len() > super::WIRE_BYTE_LIMIT {
            return false;
        }
        let Ok(crate::strict_json::Strict(report)) = serde_json::from_str(report) else {
            return false;
        };
        let storage = self.storage;
        if (report.get("disabling_edges").is_some() || report.get("guards").is_some())
            && (report.get("fairness").is_none() || report["lasso"].is_null())
        {
            return false;
        }
        if let Some(evidence) = report.get("fairness") {
            // A trace contains no grounding inventory. Even a consistent empty
            // list must match the explanation produced by this exact replay.
            let envelope = json!({"ok":true,"report":report});
            if self.presentation_digest
                != Some(Sha256::digest(envelope.to_string().as_bytes()).into())
            {
                return false;
            }
            if report["lasso"].is_null() {
                if !evidence.is_null() {
                    return false;
                }
            } else {
                let Some(edges) = Explanation::from_report(&report)
                    .and_then(|rules| Disabling::from_report(&report, &rules))
                else {
                    return false;
                };
                if let Some(raw) = report.get("guards") {
                    let Ok(limit) = serde_json::from_value::<WorkUnits>(raw["work_limit"].clone())
                    else {
                        return false;
                    };
                    if Guards::read(raw, &edges, source, limit.0).is_none() {
                        return false;
                    }
                }
            }
        }
        report["trace_sha256"] == crate::lower_hex(&Sha256::digest(trace.as_bytes()))
            && self.document(source).is_ok_and(|document| {
                crate::trace::matches_replay_payload(document, trace.as_bytes(), &report, storage)
            })
    }
}

pub(super) enum View {
    Steps {
        explain_fairness: bool,
        guard_work_limit: Option<WorkUnits>,
    },
    Diagram(crate::DiagramDetail),
}

pub(super) fn execute(
    session: &mut Session,
    source: &str,
    trace: &str,
    work_limit: Option<WorkUnits>,
    view: View,
) -> Result<Json, Diagnostic> {
    let storage = session.storage;
    let document = session.document(source)?;
    let options = ReplayOptions {
        work_limit: work_limit.map(|limit| limit.0),
        storage,
    };
    let trace_sha256 = crate::lower_hex(&Sha256::digest(trace.as_bytes()));
    let (report, explanation) = match view {
        View::Steps {
            explain_fairness: false,
            guard_work_limit: Some(_),
        } => return Err(super::bad("guard_work_limit requires explain_fairness")),
        View::Steps {
            explain_fairness: true,
            guard_work_limit,
        } => {
            let (observed, guards) = if let Some(limit) = guard_work_limit {
                let result = crate::replay_with_fairness_guards(
                    document,
                    trace.as_bytes(),
                    &options,
                    limit.0,
                )?;
                (result.transitions, Some(guard_report(result.guards, limit)))
            } else {
                (
                    crate::replay_with_fairness_transitions(document, trace.as_bytes(), &options)?,
                    None,
                )
            };
            let details = observed.replay.fairness.map(|rules| {
                let edges = Disabling::Loop {
                    rules: observed
                        .disabling_edges
                        .into_iter()
                        .map(|row| DisablingRow {
                            count: row.count,
                            sources: row.sources,
                        })
                        .collect(),
                };
                (explain(rules), edges, guards)
            });
            (observed.replay.report, Some(details))
        }
        _ => (
            crate::replay_with_options(document, trace.as_bytes(), &options)?,
            None,
        ),
    };
    match view {
        View::Steps { .. } => {
            let mut result = json!({
                "kind": "replay", "selection": selection(&report.selection), "instance": report.instance,
                "trace_sha256": trace_sha256, "witness": report.witness,
                "lasso": report.lasso, "work": report.work.to_string()
            });
            if let Some(fairness) = explanation {
                if let Some((rules, edges, guards)) = fairness {
                    result["fairness"] = json!(rules);
                    result["disabling_edges"] = json!(edges);
                    if let Some(guards) = guards {
                        result["guards"] = json!(guards);
                    }
                } else {
                    result["fairness"] = Json::Null;
                }
            }
            Ok(result)
        }
        View::Diagram(detail) => {
            let steps = report.witness.steps.len();
            if steps > 128 || display_floor(&report, detail).is_err() {
                return Err(too_large());
            }
            let diagram = crate::witness_mermaid(
                WitnessDiagramInput {
                    selection: &report.selection,
                    instance: Some(&report.instance),
                    ending: WitnessEnding::Replayed,
                    witness: &report.witness,
                    lasso: report.lasso.as_ref(),
                },
                &MermaidOptions {
                    detail,
                    ..Default::default()
                },
            );
            if diagram.text.len() > MAX_BYTES {
                return Err(too_large());
            }
            Ok(json!(Diagram::Replay {
                source_sha256: document.source_sha256.clone(),
                trace_sha256,
                selection: report.selection,
                steps,
                lasso: report.lasso,
                work: WorkUnits(report.work),
                mermaid: diagram.text,
            }))
        }
    }
}

fn too_large() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "The diagram exceeds 128 steps or 48 KiB. Use the trace viewer or export with replay --mermaid.",
    )
}

// Count only text the selected replay view always emits. Layout may collapse
// whitespace and add escapes, so the final UTF-8 length is still authoritative.
// Stream large maps and sequences into a counter before allocating labels.
struct Remaining(usize);

impl Write for Remaining {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for ch in text.chars().filter(|c| !c.is_whitespace()) {
            self.0 = self.0.checked_sub(ch.len_utf8()).ok_or(fmt::Error)?;
        }
        Ok(())
    }
}

fn display_floor(report: &crate::ReplayReport, detail: crate::DiagramDetail) -> fmt::Result {
    let mut remaining = Remaining(MAX_BYTES);
    let selection = &report.selection;
    write!(
        remaining,
        "{}{}{}",
        selection.model, selection.scenario, selection.property
    )?;
    let full = detail == crate::DiagramDetail::Full;
    if full {
        for binding in selection.bindings.iter().chain(&report.witness.initial) {
            write!(remaining, "{}{}", binding.name, binding.value)?;
        }
    }
    if report.instance.bindings != selection.bindings {
        for binding in report
            .instance
            .bindings
            .iter()
            .filter(|b| !selection.bindings.contains(b))
        {
            write!(remaining, "{}{}", binding.name, binding.value)?;
        }
    }
    if let Some(lasso) = &report.lasso {
        for binding in &lasso.grounding {
            write!(remaining, "{}{}", binding.name, binding.value)?;
        }
    }
    let mut previous = &report.witness.initial;
    for step in &report.witness.steps {
        if step.action != model_workbench_protocol::STUTTER_ACTION {
            remaining.write_str(&step.action)?;
            for binding in step.arguments.iter().chain(step.changes(previous)) {
                write!(remaining, "{}{}", binding.name, binding.value)?;
            }
        }
        previous = &step.destination;
    }
    Ok(())
}

fn explain(observed: crate::ReplayFairness) -> Explanation {
    Explanation::Loop {
        loop_start: observed.loop_start,
        loop_positions: observed.loop_positions,
        grounded_rules: observed.grounded_rules,
        rules: observed
            .rules
            .into_iter()
            .map(|row| Rule {
                action: row.action,
                arguments: row.arguments,
                strength: super::contrast::fairness_strength(row.kind),
                enabled_count: row.enabled_count,
                satisfied_count: row.satisfied_count,
                positions: row
                    .positions
                    .into_iter()
                    .map(|position| {
                        if position.satisfies {
                            Position::Satisfied
                        } else if position.enabled {
                            Position::Enabled
                        } else {
                            Position::Disabled
                        }
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn guard_report(report: crate::ReplayGuardReport, work_limit: WorkUnits) -> Guards {
    use crate::GuardEvidence as G;
    Guards {
        kind: Version::V1,
        work_limit,
        work: WorkUnits(report.work),
        exhausted: report.exhausted,
        unstarted: report.unstarted,
        edges: report
            .edges
            .into_iter()
            .map(|edge| Edge {
                rule: edge.rule,
                source: edge.source,
                evidence: match edge.evidence {
                    G::FalseGuard { span, .. } => Evidence::FalseGuard { span },
                    G::UnchangedUpdate => Evidence::UnchangedUpdate,
                    G::RelationWithoutChangingSuccessor => {
                        Evidence::RelationWithoutChangingSuccessor
                    }
                    G::Cutoff => Evidence::Cutoff,
                    G::Unavailable => Evidence::Unavailable,
                },
            })
            .collect(),
    }
}
