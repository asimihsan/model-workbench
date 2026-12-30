//! Observe a declared check without extending its traversal past its verdict.
use super::branch_observation::branch_coverage;
use super::{Observation, TemporalQualityObservation, check_meter, run_selected};
use crate::elaborate::{
    BranchSites, SelectedQuery, elaborate_invariant_branches, elaborate_with_storage,
};
use crate::quality::action_activity_report;
use crate::{
    ActionActivityReport, Atom, CheckOptions, Coverage, Document, InvariantBranchCoverage,
    ObservedCheck, Outcome, QueryDescription, QueryKind, TriggerCoverage, Value, report,
};

/// An example of a named atom that never triggered one response clause.
#[derive(Debug)]
pub struct AtomTriggerExample {
    /// Zero-based position of the response clause.
    pub clause: usize,
    pub atom: Atom,
}

#[derive(Debug)]
pub struct QualityCheck {
    pub check: ObservedCheck,
    pub branches: Option<InvariantBranchCoverage>,
    pub actions: Option<ActionActivityReport>,
    pub pending_actions: Option<crate::PendingActionCoverage>,
    /// Bounded examples from an exhaustive check of one initialized configuration.
    pub atom_trigger_absences: Vec<AtomTriggerExample>,
}

/// Collect evidence from the states and edges encountered by a fresh ordinary check.
/// Presence can be observed early. Action absence requires a completed labeled search.
pub fn check_with_quality_coverage(
    document: &Document,
    query: &QueryDescription,
    options: &CheckOptions,
) -> QualityCheck {
    check_with_quality_progress(document, query, options).0
}

/// Collect the quality observations and active temporal cutoff phase in one check.
pub fn check_with_quality_progress(
    document: &Document,
    query: &QueryDescription,
    options: &CheckOptions,
) -> (QualityCheck, Option<crate::TemporalCutoffPhase>) {
    let root = document.tree.root();
    let scenario = &query.scenario;
    let property = &query.property;
    let mut sites = BranchSites::default();
    let mut branches = None;
    let mut triggers = TriggerCoverage::NotStarted;
    let mut initialized = 0;
    let mut actions = None;
    let mut work = 0;
    let mut absences = Vec::new();
    let mut pending_actions = None;
    let mut cutoff_phase = None;
    let mut observe_branches = query.kind == QueryKind::Invariant;
    let selected = if observe_branches {
        match elaborate_invariant_branches(root, scenario, property, options.storage, &mut sites) {
            Ok(selection) => Ok(selection),
            Err(error) => {
                observe_branches = false;
                branches = Some(InvariantBranchCoverage::Unsupported(error.message));
                elaborate_with_storage(root, scenario, property, options.storage)
            }
        }
    } else {
        elaborate_with_storage(root, scenario, property, options.storage)
    };
    let result = selected.and_then(|selected| {
        let behavior = !matches!(&selected.plan, SelectedQuery::Structural { .. });
        let action_names: Vec<_> = if behavior {
            selected
                .actions
                .iter()
                .map(|action| action.name.clone())
                .collect()
        } else {
            Vec::new()
        };
        let meter = check_meter(options)
            .with_branch_sites(sites.sites.len())
            .with_action_activity(action_names.len());
        let selection = report::selection(&selected, scenario, property);
        let result = run_selected(
            document,
            selected,
            selection,
            None,
            options,
            &meter,
            Some(Observation::Quality {
                triggers: &mut triggers,
                initialized: &mut initialized,
                temporal: TemporalQualityObservation {
                    atom_trigger_absences: &mut absences,
                    pending_actions: &mut pending_actions,
                    cutoff_phase: &mut cutoff_phase,
                },
            }),
        );
        work = meter.work();
        if observe_branches {
            branches = Some(branch_coverage(sites, &meter, &result));
        }
        if behavior {
            let exhaustive = initialized != 0
                && result.as_ref().is_ok_and(|report| {
                    report.coverage == Coverage::Labeled
                        && matches!(report.outcome, Outcome::Holds | Outcome::Unreachable)
                        && report.stats.named_edges
                            == meter
                                .action_activity()
                                .fold(0u64, |sum, count| sum.saturating_add(count.named))
                });
            actions = Some(action_activity_report(
                action_names,
                meter.action_activity(),
                initialized,
                exhaustive,
            ));
        }
        result
    });
    let atom_trigger_absences = result.as_ref().map_or_else(
        |_| Vec::new(),
        |check| {
            absences
                .into_iter()
                .filter_map(|absence| {
                    let Value::Atom(atom) = report::named(&check.selection.scope, absence.atom)
                    else {
                        return None;
                    };
                    Some(AtomTriggerExample {
                        clause: absence.clause,
                        atom,
                    })
                })
                .collect()
        },
    );
    let quality = QualityCheck {
        check: ObservedCheck {
            result,
            trigger_coverage: triggers,
            work,
        },
        branches,
        actions,
        pending_actions,
        atom_trigger_absences,
    };
    (quality, cutoff_phase)
}
