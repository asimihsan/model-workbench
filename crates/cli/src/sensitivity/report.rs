//! Present sensitivity comparisons and save linked evidence.

use std::io::Write;

use model_workbench::{
    Diagnostic, DiagnosticKind, Document, FaultActivation, Instance, Outcome, QualityFinding,
    RuleInteraction, RuleSensitivityCell, RuleSensitivityEvidence, RuleSensitivityReport,
    RuleSettingIdentity, SelectionInfo, WorkUnits, recreate_rule_setting,
};
use model_workbench_protocol::{
    event_subsets::{EventComparison, EventParameterSummary, EventSummary},
    rule_subsets::SubsetSummary,
    sensitivity::RuleRemovalComparison,
};
use serde::Serialize;

use super::Request;
use crate::{args, files, output_error};

mod explain;
mod subsets;
mod text;

pub(super) struct Metadata<'a> {
    pub(super) schema: &'static str,
    pub(super) subsets: Option<&'a SubsetSummary>,
    pub(super) events: Option<&'a EventSummary>,
    pub(super) event_comparisons: Option<&'a [EventComparison]>,
    pub(super) event_parameter: Option<&'a EventParameterSummary>,
    pub(super) rule_removals: Option<&'a [RuleRemovalComparison]>,
}

#[derive(Serialize)]
struct Report<'a> {
    schema: &'static str,
    work_limit: WorkUnits,
    cell_work_limit: WorkUnits,
    charged_work: WorkUnits,
    rows: Vec<Row<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subsets: Option<&'a SubsetSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<&'a EventSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event_comparisons: Option<&'a [EventComparison]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event_parameter: Option<&'a EventParameterSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rule_removals: Option<&'a [RuleRemovalComparison]>,
}

#[derive(Serialize)]
struct Row<'a> {
    identity: &'a RuleSettingIdentity,
    #[serde(skip_serializing_if = "Option::is_none")]
    effective: Option<&'a Instance>,
    cells: Vec<Cell<'a>>,
}

#[derive(Serialize)]
struct Cell<'a> {
    property: &'a str,
    status: Status,
    selection: Option<&'a SelectionInfo>,
    diagnostic: Option<DiagnosticKind>,
    work: Option<WorkUnits>,
    evidence: Evidence,
    interaction: Option<RuleInteraction>,
    trigger: Trigger,
    #[serde(skip_serializing_if = "Option::is_none")]
    fault_activation: Option<FaultActivation>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Holds,
    Violation,
    Cutoff,
    Unstarted,
    NoAdmissibleConfiguration,
    Error,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Holds => "Holds",
            Self::Violation => "Violation",
            Self::Cutoff => "Cutoff",
            Self::Unstarted => "Unstarted",
            Self::NoAdmissibleConfiguration => "No admissible configuration",
            Self::Error => "Error",
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Evidence {
    NotApplicable,
    Verified {
        trace_sha256: String,
        work: WorkUnits,
        model_file: Option<String>,
        trace_file: Option<String>,
        artifact_error: Option<String>,
    },
    Incomplete {
        diagnostic: DiagnosticKind,
        reserved_work: WorkUnits,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Trigger {
    NotApplicable,
    Observed,
    Absent,
    Unknown,
}

fn trigger(cell: &RuleSensitivityCell) -> Trigger {
    use model_workbench::TriggerCoverage;

    let Some(check) = &cell.check else {
        return Trigger::Unknown;
    };
    match check.trigger_finding() {
        QualityFinding::TriggerPresent => Trigger::Observed,
        QualityFinding::TriggerAbsent => Trigger::Absent,
        _ if check.trigger_coverage == TriggerCoverage::NotApplicable => Trigger::NotApplicable,
        _ => Trigger::Unknown,
    }
}

fn result(cell: &RuleSensitivityCell) -> (Status, Option<&SelectionInfo>, Option<DiagnosticKind>) {
    match cell.check.as_ref().map(|check| &check.result) {
        None => (Status::Unstarted, None, None),
        Some(Ok(result)) => {
            let status = match result.outcome {
                Outcome::Holds => Status::Holds,
                Outcome::Violation => Status::Violation,
                Outcome::Cutoff => Status::Cutoff,
                _ => Status::Error,
            };
            (status, Some(&result.selection), None)
        }
        Some(Err(error)) => {
            let status = match error.kind {
                DiagnosticKind::NoInstance => Status::NoAdmissibleConfiguration,
                DiagnosticKind::Cutoff => Status::Cutoff,
                _ => Status::Error,
            };
            (status, None, Some(error.kind))
        }
    }
}

pub(super) fn write(
    out: &mut impl Write,
    request: &Request,
    document: &Document,
    checked: &RuleSensitivityReport,
    metadata: Metadata<'_>,
) -> Result<u8, Diagnostic> {
    let mut report = Report {
        schema: metadata.schema,
        work_limit: WorkUnits(request.limits.total_work_limit),
        cell_work_limit: WorkUnits(request.limits.cell_work_limit),
        charged_work: WorkUnits(checked.charged_work),
        rows: Vec::with_capacity(checked.rows.len()),
        subsets: metadata.subsets,
        events: metadata.events,
        event_comparisons: metadata.event_comparisons,
        event_parameter: metadata.event_parameter,
        rule_removals: metadata.rule_removals,
    };
    let mut tally = crate::exit::Tally::default();
    for (row_index, row) in checked.rows.iter().enumerate() {
        let mut cells = Vec::with_capacity(row.cells.len());
        let mut model_file = None;
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let (status, selection, diagnostic) = result(cell);
            match status {
                Status::Holds if cell.activation.is_none() => tally.passed += 1,
                Status::Violation if cell.activation.is_none() => tally.failed += 1,
                Status::Holds | Status::Violation => {}
                Status::Cutoff | Status::Unstarted => tally.cutoff += 1,
                Status::NoAdmissibleConfiguration | Status::Error => tally.errors += 1,
            }
            let evidence = match &cell.evidence {
                RuleSensitivityEvidence::NotApplicable => Evidence::NotApplicable,
                RuleSensitivityEvidence::Verified { trace, work } => {
                    let (mut trace_file, mut artifact_error) = (None, None);
                    if let Some(dir) = &request.trace_dir {
                        let model = model_file.get_or_insert_with(|| {
                            let derived = recreate_rule_setting(document, &row.identity)?;
                            let name = format!("{row_index:03}.model");
                            files::publish(&dir.join(&name), derived.source.as_bytes())?;
                            Ok::<_, Diagnostic>(name)
                        });
                        match model {
                            Ok(_) => {
                                let name = format!("{row_index:03}-{cell_index:03}.trace.json");
                                match files::publish(&dir.join(&name), trace) {
                                    Ok(()) => trace_file = Some(name),
                                    Err(error) => artifact_error = Some(error.to_string()),
                                }
                            }
                            Err(error) => artifact_error = Some(error.to_string()),
                        }
                    }
                    if artifact_error.is_some() {
                        tally.errors += 1;
                    }
                    Evidence::Verified {
                        trace_sha256: crate::result_json::sha256(trace),
                        work: WorkUnits(*work),
                        model_file: model_file
                            .as_ref()
                            .and_then(|file| file.as_ref().ok())
                            .cloned(),
                        trace_file,
                        artifact_error,
                    }
                }
                RuleSensitivityEvidence::Incomplete {
                    diagnostic,
                    reserved_work,
                } => {
                    tally.cutoff += 1;
                    Evidence::Incomplete {
                        diagnostic: diagnostic.kind,
                        reserved_work: WorkUnits(*reserved_work),
                    }
                }
            };
            cells.push(Cell {
                property: &cell.property,
                status,
                selection,
                diagnostic,
                work: cell.check.as_ref().map(|check| WorkUnits(check.work)),
                evidence,
                interaction: cell.interaction,
                trigger: trigger(cell),
                fault_activation: cell.activation,
            });
        }
        report.rows.push(Row {
            identity: &row.identity,
            effective: row.effective.as_ref(),
            cells,
        });
    }

    if request.json {
        serde_json::to_writer(&mut *out, &report)
            .map_err(|error| args::input(format!("could not write sensitivity report: {error}")))?;
        writeln!(out).map_err(output_error)?;
    } else {
        text::write(out, &report, request.trace_dir.as_deref())?;
    }
    Ok(tally.code())
}
