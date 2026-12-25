use crate::elaborate::{Elaboration, SelectedQuery, Selection};
use crate::queries::observe_selection;
use crate::report::named;
use crate::{
    CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, Instance,
    ObservedCheck, Outcome,
};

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

fn preflight<'a>(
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
