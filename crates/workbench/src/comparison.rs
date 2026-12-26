use std::rc::Rc;

use model_workbench_core::{self as core, TemporalGraphSession};

use crate::elaborate::{Elaboration, SelectedQuery, Selection};
use crate::queries::observe_selection;
use crate::report::named;
use crate::{
    CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Instance,
    ObservedCheck, Outcome,
};

pub use core::GraphReuseStats;

pub const FAIRNESS_PROBE_LIMIT: usize = 64;

/// The attempted checks in caller order and the suffix left unstarted.
#[derive(Debug)]
pub struct FairnessComparison {
    pub probes: Vec<FairnessProbe>,
    pub unstarted: Vec<String>,
    /// Total charged work across all attempted checks.
    pub work: u64,
}

/// An ordinary check of the original named scenario.
#[derive(Debug)]
pub struct FairnessProbe {
    pub scenario: String,
    pub check: ObservedCheck,
}

/// Compare a temporal property across selected scenarios in one document.
/// Each scenario must resolve to the same scope and complete constant
/// assignment. Use declared scenario assumptions to vary fairness.
///
/// Preflight validates the complete list. Each attempted check searches
/// afresh and receives the remaining work budget. A cutoff or diagnostic
/// ends the comparison. Charging covers check execution, apart from source
/// elaboration and preflight. Witness replay has its own budget.
pub fn compare_fairness(
    document: &Document,
    property: &str,
    scenarios: &[&str],
    instance: Option<&Instance>,
    options: &CheckOptions,
) -> Result<FairnessComparison, Diagnostic> {
    compare(document, property, scenarios, instance, options, None)
}

/// Compare the same exact scenarios while retaining one complete graph in
/// this request. Graph hits still pay the ordinary construction charge.
/// If that charge exceeds the remaining budget, traverse afresh to report
/// the ordinary partial graph. Counts describe physical builds and hits.
pub fn compare_fairness_reusing_graph(
    document: &Document,
    property: &str,
    scenarios: &[&str],
    instance: Option<&Instance>,
    options: &CheckOptions,
) -> Result<(FairnessComparison, GraphReuseStats), Diagnostic> {
    let mut reuse = GraphReuse::default();
    let comparison = compare(
        document,
        property,
        scenarios,
        instance,
        options,
        Some(&mut reuse),
    )?;
    Ok((comparison, reuse.stats()))
}

fn compare(
    document: &Document,
    property: &str,
    scenarios: &[&str],
    instance: Option<&Instance>,
    options: &CheckOptions,
    mut reuse: Option<&mut GraphReuse>,
) -> Result<FairnessComparison, Diagnostic> {
    if !(1..=FAIRNESS_PROBE_LIMIT).contains(&scenarios.len()) {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("a fairness comparison requires 1 to {FAIRNESS_PROBE_LIMIT} scenarios"),
        ));
    }
    let elaboration = preflight(document, property, scenarios, instance, options)?;

    let limit = options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let mut remaining = limit;
    let mut probe_options = options.clone();
    let mut probes = Vec::with_capacity(scenarios.len());
    for &scenario in scenarios {
        if remaining == 0 {
            break;
        }
        probe_options.work_limit = Some(remaining);
        let selected = elaboration.select(scenario, property, options.storage);
        let check = observe_selection(
            document,
            scenario,
            property,
            instance,
            &probe_options,
            selected,
            reuse.as_deref_mut(),
        );
        remaining -= check.work;
        let stop = match &check.result {
            Ok(report) => report.outcome == Outcome::Cutoff,
            Err(_) => true,
        };
        probes.push(FairnessProbe {
            scenario: scenario.to_owned(),
            check,
        });
        if stop {
            break;
        }
    }
    Ok(FairnessComparison {
        unstarted: scenarios[probes.len()..]
            .iter()
            .map(|&name| name.to_owned())
            .collect(),
        probes,
        work: limit - remaining,
    })
}

type FixedConstants = Vec<(String, Option<core::Value>)>;

#[derive(Default)]
pub(crate) struct GraphReuse {
    current: Option<(FixedConstants, TemporalGraphSession)>,
    previous: GraphReuseStats,
}

impl GraphReuse {
    /// Only invoked after comparison preflight. Within this document and
    /// shared ordered scope, transition lowering depends on declarations
    /// and fixed constants. Scenario assumptions affect only the query.
    /// Options are fixed per request and each selected template has already
    /// applied them. A differing fixed/free mask starts a new session.
    pub(crate) fn session(
        &mut self,
        model: &Rc<core::CheckedTemplate>,
        constants: &[(String, Option<core::Value>)],
    ) -> &mut TemporalGraphSession {
        if self
            .current
            .as_ref()
            .is_none_or(|(fixed, _)| fixed != constants)
        {
            self.previous = self.stats();
            self.current = Some((
                constants.to_vec(),
                TemporalGraphSession::new(Rc::clone(model)),
            ));
        }
        &mut self.current.as_mut().expect("configured session").1
    }

    fn stats(&self) -> GraphReuseStats {
        let current = self
            .current
            .as_ref()
            .map_or_else(GraphReuseStats::default, |(_, session)| session.stats());
        GraphReuseStats {
            builds: self.previous.builds + current.builds,
            hits: self.previous.hits + current.hits,
        }
    }
}

pub(crate) fn preflight<'a>(
    document: &'a Document,
    property: &str,
    scenarios: &[&str],
    instance: Option<&Instance>,
    options: &CheckOptions,
) -> Result<Elaboration<'a>, Diagnostic> {
    #[cfg(feature = "instrumentation")]
    let _phase = crate::observe::span(crate::observe::Phase::ComparisonPreflight);
    let elaboration = Elaboration::read(document.tree.root())?;
    let mut reference: Option<Selection> = None;
    for &scenario in scenarios {
        let selected = elaboration.select(scenario, property, options.storage)?;
        if !matches!(&selected.plan, SelectedQuery::Temporal { .. }) {
            return Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "fairness comparison requires a temporal property",
            ));
        }
        if let Some(instance) = instance {
            validate_pin(&selected, instance, scenario)?;
        } else if selected.constants.iter().any(|(_, value)| value.is_none()) {
            return Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                format!("scenario {scenario} requires a pinned instance"),
            ));
        }
        if let Some(reference) = &reference {
            if selected.atoms != reference.atoms
                || (instance.is_none() && selected.constants != reference.constants)
            {
                return Err(Diagnostic::new(
                    DiagnosticKind::Input,
                    format!("scenario {scenario} changes the comparison scope or constants"),
                ));
            }
        } else {
            reference = Some(selected);
        }
    }
    Ok(elaboration)
}

// The ordinary check validates types and fact admission. Preflight binds all
// scenarios to the same scope and verifies each scenario's fixed values.
fn validate_pin(
    selected: &Selection,
    instance: &Instance,
    scenario: &str,
) -> Result<(), Diagnostic> {
    if selected.atoms != instance.scope {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("scenario {scenario} has a different scope from the comparison instance"),
        ));
    }
    if selected.constants.len() != instance.bindings.len()
        || selected
            .constants
            .iter()
            .zip(&instance.bindings)
            .any(|((name, fixed), binding)| {
                *name != binding.name
                    || fixed.as_ref().is_some_and(|expected| {
                        named(&selected.atoms, expected.clone()) != binding.value
                    })
            })
    {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("scenario {scenario} has incompatible comparison instance bindings"),
        ));
    }
    Ok(())
}
