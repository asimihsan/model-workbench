use std::borrow::Cow;

use model_workbench_protocol::{WorkUnits, fairness::v1 as wire};

use super::*;
use crate::check::versioned::{diagnostic as wire_diagnostic, engine};
use crate::result_json::embedded_report;

fn scenario(ordinal: usize, name: &str) -> wire::Scenario<'_> {
    wire::Scenario {
        ordinal,
        scenario: name.into(),
    }
}

pub(super) fn header(
    out: &mut impl Write,
    request: &Request,
    source_sha256: Option<&str>,
    instance: Option<&model_workbench::Instance>,
    error: Option<&Diagnostic>,
) -> Result<(), Diagnostic> {
    let (mode, requested) = match &request.scope {
        Scope::Relaxation(_) => unreachable!("handled before comparison"),
        Scope::Scenarios(names) => (
            wire::Mode::Scenarios,
            names
                .iter()
                .enumerate()
                .map(|(ordinal, name)| wire::RequestedScenario {
                    identity: scenario(ordinal, name),
                    coordinates: None,
                })
                .collect(),
        ),
        Scope::Settings(settings) => (
            wire::Mode::Settings,
            settings
                .iter()
                .enumerate()
                .map(|(ordinal, item)| wire::RequestedScenario {
                    identity: scenario(ordinal, &item.scenario),
                    coordinates: Some(Cow::Borrowed(&item.coordinates)),
                })
                .collect(),
        ),
    };
    let settings = mode == wire::Mode::Settings;
    let header = wire::Header {
        schema: wire::Schema::FairnessV1,
        engine: engine(),
        source_sha256: source_sha256.map(Into::into),
        request: wire::Request {
            property: request.property.as_str().into(),
            mode,
            order: settings.then_some(wire::Order::CallerCoordinates),
            universe: settings.then_some(wire::Universe::Listed),
            scenarios: requested,
            instance_requested: request.instance.is_some(),
            instance: instance.map(Cow::Borrowed),
            trace_requested: request.trace_dir.is_some(),
            reuse_graph: request.reuse_graph,
            work_limit: WorkUnits(request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT)),
        },
        diagnostic: error.map(wire_diagnostic),
    };
    let mut bytes =
        serde_json::to_vec(&wire_value(header)?).map_err(|error| output_error(error.into()))?;
    bytes.pop();
    out.write_all(&bytes).map_err(output_error)?;
    out.write_all(b",\"rows\":[").map_err(output_error)
}

fn wire_value(value: impl serde::Serialize) -> Result<serde_json::Value, Diagnostic> {
    // Keep the legacy key ordering while streaming one row at a time.
    serde_json::to_value(value).map_err(|error| output_error(error.into()))
}

pub(super) fn row(
    out: &mut impl Write,
    ordinal: usize,
    name: &str,
    checked: Option<&model_workbench::ObservedCheck>,
    settings: Option<&SettingSummary<'_>>,
    evidence: Option<&ReplayResult>,
) -> Result<(), Diagnostic> {
    if ordinal != 0 {
        out.write_all(b",").map_err(output_error)?;
    }
    let (status, result, diagnostic) = match checked.map(|check| &check.result) {
        Some(Ok(report)) => (
            wire::RowStatus::Checked,
            Some(embedded_report(report)),
            None,
        ),
        Some(Err(error)) => (
            wire::RowStatus::Diagnostic,
            None,
            Some(wire_diagnostic(error)),
        ),
        None => (wire::RowStatus::Unstarted, None, None),
    };
    let row = wire::Row {
        identity: scenario(ordinal, name),
        status,
        work: checked.map(|check| WorkUnits(check.work)),
        result,
        diagnostic,
        trigger_coverage: checked
            .map(|check| crate::quality::trigger_coverage(&check.trigger_coverage)),
        setting: settings.map(|settings| {
            let (minimality, predecessor) = match settings.minimality[ordinal] {
                FairnessMinimality::Minimal => (wire::Minimality::MinimalAmongListed, None),
                FairnessMinimality::Dominated { predecessor } => {
                    (wire::Minimality::Dominated, Some(predecessor))
                }
                FairnessMinimality::UnresolvedPredecessor { predecessor } => {
                    (wire::Minimality::UnresolvedPredecessor, Some(predecessor))
                }
                FairnessMinimality::Violates => (wire::Minimality::Violates, None),
                FairnessMinimality::Unresolved => (wire::Minimality::Unresolved, None),
            };
            wire::Setting {
                coordinates: Cow::Borrowed(&settings.settings[ordinal].coordinates),
                minimality,
                predecessor: predecessor
                    .map(|index| scenario(index, &settings.settings[index].scenario)),
            }
        }),
        evidence: evidence.map(replay_json),
    };
    serde_json::to_writer(out, &wire_value(row)?).map_err(|error| output_error(error.into()))
}

fn replay_json(evidence: &ReplayResult) -> wire::ReplayEvidence<'_> {
    match evidence {
        ReplayResult::Unstarted => wire::ReplayEvidence::Unstarted { verified_work: () },
        ReplayResult::Failed(error) => wire::ReplayEvidence::Diagnostic {
            verified_work: (),
            diagnostic: wire_diagnostic(error),
        },
        ReplayResult::Verified { work, publication } => wire::ReplayEvidence::Verified {
            verified_work: WorkUnits(*work),
            trace: match publication {
                Some(Ok((_, name, digest))) => wire::TracePublication::Saved {
                    name: name.as_str().into(),
                    sha256: digest
                        .as_deref()
                        .expect("saved JSON fairness traces include a digest")
                        .into(),
                },
                Some(Err(error)) => wire::TracePublication::Failed {
                    diagnostic: wire_diagnostic(error),
                },
                None => wire::TracePublication::NotRequested {},
            },
        },
    }
}

pub(super) struct Summary<'a> {
    pub sufficient: Option<(usize, &'a str)>,
    pub comparison_status: &'a str,
    pub evidence_status: &'a str,
    pub check_work: u64,
    pub verified_work: u64,
}

fn completion(value: &str) -> wire::Completion {
    match value {
        "complete" => wire::Completion::Complete,
        "partial" => wire::Completion::Partial,
        _ => unreachable!("invalid fairness comparison status"),
    }
}

pub(super) fn finish(out: &mut impl Write, status: Option<Summary<'_>>) -> Result<(), Diagnostic> {
    let summary = status.map(|status| wire::Summary {
        sufficient: status
            .sufficient
            .map(|(ordinal, name)| scenario(ordinal, name)),
        comparison: completion(status.comparison_status),
        evidence: completion(status.evidence_status),
        check_work: WorkUnits(status.check_work),
        verified_replay_work: WorkUnits(status.verified_work),
    });
    out.write_all(b"],\"summary\":").map_err(output_error)?;
    serde_json::to_writer(&mut *out, &wire_value(summary)?)
        .map_err(|error| output_error(error.into()))?;
    writeln!(out, "}}").map_err(output_error)
}
