use std::collections::BTreeSet;

use crate::{
    CheckOptions, Diagnostic, DiagnosticKind, Document, FAIRNESS_PROBE_LIMIT, FairnessComparison,
    GraphReuseStats, Instance, Outcome, compare_fairness, compare_fairness_reusing_graph,
};

/// Maximum number of coordinates in a caller's setting order.
pub const FAIRNESS_AXIS_LIMIT: usize = 64;

/// A named scenario and its position in the caller's finite setting order.
///
/// Coordinates must have equal length across the request. A setting is
/// strictly lower if every coordinate is at most the corresponding coordinate
/// and at least one is smaller. The coordinates express the caller's order.
/// The checker does not infer implications between named scenarios from them.
#[derive(Clone, Copy, Debug)]
pub struct FairnessSetting<'a> {
    pub scenario: &'a str,
    pub coordinates: &'a [u8],
}

/// Result for one member of the supplied universe of settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FairnessMinimality {
    /// The property holds and every listed strict predecessor exactly violates.
    Minimal,
    /// The property holds at this setting and at the given strict predecessor.
    Dominated { predecessor: usize },
    /// The property holds, but the given predecessor lacks an exact verdict.
    UnresolvedPredecessor { predecessor: usize },
    /// The exact check found a violation.
    Violates,
    /// The check has no exact pass or violation.
    Unresolved,
}

/// Minimality in the supplied finite universe, with ordinary check evidence.
#[derive(Debug)]
pub struct FairnessMinimalityReport {
    /// Exact probes, their trigger coverage and witnesses, and the unstarted tail.
    pub comparison: FairnessComparison,
    /// Coordinates of every supplied setting, including the unstarted tail.
    pub coordinates: Vec<Vec<u8>>,
    /// One status per input setting, in caller order. Predecessor indices are
    /// zero-based into that same order.
    pub minimality: Vec<FairnessMinimality>,
}

/// Compare named settings under one work budget and classify their minimality.
///
/// Supply each named scenario and coordinate vector at most once. The explicit
/// list is the entire universe for the report. A passing setting can be minimal
/// even when settings outside that list were omitted or left unspecified.
/// The report keeps vacuous holds as exact holds and retains the trigger
/// observations that explain them. Check and replay witnesses through the
/// ordinary API and original scenario.
pub fn compare_fairness_minimality(
    document: &Document,
    property: &str,
    settings: &[FairnessSetting<'_>],
    instance: Option<&Instance>,
    options: &CheckOptions,
) -> Result<FairnessMinimalityReport, Diagnostic> {
    let scenarios = setting_scenarios(settings)?;
    let comparison = compare_fairness(document, property, &scenarios, instance, options)?;
    Ok(classify_comparison(settings, comparison))
}

/// Classify the same listed settings while reusing at most one completed
/// graph within the request. Hits pay the ordinary graph construction charge.
/// The result retains exact probes, unresolved settings, and ordinary evidence.
/// The statistics describe physical graph builds and hits.
pub fn compare_fairness_minimality_reusing_graph(
    document: &Document,
    property: &str,
    settings: &[FairnessSetting<'_>],
    instance: Option<&Instance>,
    options: &CheckOptions,
) -> Result<(FairnessMinimalityReport, GraphReuseStats), Diagnostic> {
    let scenarios = setting_scenarios(settings)?;
    let (comparison, reuse) =
        compare_fairness_reusing_graph(document, property, &scenarios, instance, options)?;
    Ok((classify_comparison(settings, comparison), reuse))
}

fn setting_scenarios<'a>(settings: &[FairnessSetting<'a>]) -> Result<Vec<&'a str>, Diagnostic> {
    validate(settings)?;
    Ok(settings.iter().map(|setting| setting.scenario).collect())
}

fn classify_comparison(
    settings: &[FairnessSetting<'_>],
    comparison: FairnessComparison,
) -> FairnessMinimalityReport {
    let mut evidence = vec![Evidence::Unresolved; settings.len()];
    for (entry, probe) in evidence.iter_mut().zip(&comparison.probes) {
        *entry = match probe.check.result.as_ref().map(|report| report.outcome) {
            Ok(Outcome::Holds) => Evidence::Holds,
            Ok(Outcome::Violation) => Evidence::Violates,
            _ => Evidence::Unresolved,
        };
    }
    let minimality = classify(settings, &evidence);
    FairnessMinimalityReport {
        comparison,
        coordinates: settings
            .iter()
            .map(|setting| setting.coordinates.to_vec())
            .collect(),
        minimality,
    }
}

fn validate(settings: &[FairnessSetting<'_>]) -> Result<(), Diagnostic> {
    if !(1..=FAIRNESS_PROBE_LIMIT).contains(&settings.len()) {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("a fairness universe requires 1 to {FAIRNESS_PROBE_LIMIT} settings"),
        ));
    }
    let axes = settings[0].coordinates.len();
    if axes > FAIRNESS_AXIS_LIMIT {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            format!("fairness settings support at most {FAIRNESS_AXIS_LIMIT} coordinates"),
        ));
    }
    let mut names = BTreeSet::new();
    let mut points = BTreeSet::new();
    for setting in settings {
        if setting.coordinates.len() != axes {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                "fairness settings must have the same number of coordinates",
            ));
        }
        if !names.insert(setting.scenario) {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                format!("fairness scenario {} is listed twice", setting.scenario),
            ));
        }
        if !points.insert(setting.coordinates) {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                "fairness settings must have distinct coordinate vectors",
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Evidence {
    Holds,
    Violates,
    Unresolved,
}

fn classify(settings: &[FairnessSetting<'_>], evidence: &[Evidence]) -> Vec<FairnessMinimality> {
    settings
        .iter()
        .zip(evidence)
        .map(|(setting, result)| match result {
            Evidence::Holds => classify_passing(setting.coordinates, settings, evidence),
            Evidence::Violates => FairnessMinimality::Violates,
            Evidence::Unresolved => FairnessMinimality::Unresolved,
        })
        .collect()
}

fn classify_passing(
    point: &[u8],
    settings: &[FairnessSetting<'_>],
    evidence: &[Evidence],
) -> FairnessMinimality {
    let mut unresolved = None;
    for (predecessor, (setting, result)) in settings.iter().zip(evidence).enumerate() {
        let lower = setting.coordinates;
        if lower != point && lower.iter().zip(point).all(|(a, b)| a <= b) {
            match result {
                Evidence::Holds => return FairnessMinimality::Dominated { predecessor },
                Evidence::Unresolved => {
                    unresolved.get_or_insert(predecessor);
                }
                Evidence::Violates => {}
            }
        }
    }
    match unresolved {
        Some(predecessor) => FairnessMinimality::UnresolvedPredecessor { predecessor },
        None => FairnessMinimality::Minimal,
    }
}

#[cfg(test)]
mod tests;
