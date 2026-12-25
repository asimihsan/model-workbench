use serde_json::{Value, json};

use super::*;
use crate::result_json::{diagnostic, engine, report_json};

pub(super) fn header(
    out: &mut impl Write,
    request: &Request,
    source_sha256: Option<&str>,
    instance: Option<&model_workbench::Instance>,
    error: Option<&Diagnostic>,
) -> Result<(), Diagnostic> {
    let requested: Vec<_> = match &request.scope {
        Scope::Relaxation(_) => unreachable!("handled before comparison"),
        Scope::Scenarios(names) => names.iter().enumerate().map(|(ordinal, name)| {
            json!({"ordinal": ordinal, "scenario": name})
        }).collect(),
        Scope::Settings(settings) => settings.iter().enumerate().map(|(ordinal, item)| {
            json!({"ordinal": ordinal, "scenario": item.scenario, "coordinates": item.coordinates})
        }).collect(),
    };
    let settings = matches!(&request.scope, Scope::Settings(_));
    let value = json!({
        "schema": "model-workbench/fairness/v1",
        "engine": engine(),
        "source_sha256": source_sha256,
        "request": {
            "property": request.property,
            "mode": match request.scope { Scope::Scenarios(_) => "scenarios", Scope::Settings(_) => "settings", Scope::Relaxation(_) => unreachable!("handled before comparison") },
            "order": settings.then_some("caller_coordinates"),
            "universe": settings.then_some("listed"),
            "scenarios": requested,
            "instance_requested": request.instance.is_some(),
            "instance": instance,
            "trace_requested": request.trace_dir.is_some(),
            "reuse_graph": request.reuse_graph,
            "work_limit": request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT).to_string(),
        },
        "diagnostic": error.map(diagnostic),
    });
    let mut bytes = serde_json::to_vec(&value).map_err(|error| output_error(error.into()))?;
    bytes.pop();
    out.write_all(&bytes).map_err(output_error)?;
    out.write_all(b",\"rows\":[").map_err(output_error)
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
    let row = json!({
        "ordinal": ordinal,
        "scenario": name,
        "status": match checked.map(|check| &check.result) {
            Some(Ok(_)) => "checked",
            Some(Err(_)) => "diagnostic",
            None => "unstarted",
        },
        "work": checked.map(|check| check.work.to_string()),
        "result": checked.and_then(|check| check.result.as_ref().ok()).map(|report| report_json(report, None)),
        "diagnostic": checked.and_then(|check| check.result.as_ref().err()).map(diagnostic),
        "trigger_coverage": checked.map(|check| coverage(&check.trigger_coverage)),
        "setting": settings.map(|settings| {
            let (kind, predecessor) = settings.classification(ordinal);
            json!({
                "coordinates": settings.settings[ordinal].coordinates,
                "minimality": kind,
                "predecessor": predecessor.map(|index| json!({
                    "ordinal": index,
                    "scenario": settings.settings[index].scenario,
                })),
            })
        }),
        "evidence": evidence.map(replay_json),
    });
    serde_json::to_writer(out, &row).map_err(|error| output_error(error.into()))
}

fn coverage(coverage: &TriggerCoverage) -> Value {
    match coverage {
        TriggerCoverage::NotApplicable => json!({"status": "not_applicable"}),
        TriggerCoverage::NotStarted => json!({"status": "not_started"}),
        TriggerCoverage::Observed {
            admissible_instances,
            initialized_instances,
            scans,
        } => json!({
            "status": "observed",
            "exhaustive": scans.exhaustive,
            "admissible_instances": admissible_instances.to_string(),
            "initialized_instances": initialized_instances.to_string(),
            "responses": scans.responses.iter().map(|response| json!({
                "no_trigger": response.no_trigger.to_string(),
                "immediate": response.immediate.to_string(),
                "pending": response.pending.to_string(),
                "pending_seeds": response.pending_seeds.to_string(),
            })).collect::<Vec<_>>(),
        }),
    }
}

fn replay_json(evidence: &ReplayResult) -> Value {
    match evidence {
        ReplayResult::Unstarted => json!({"status": "unstarted", "verified_work": null}),
        ReplayResult::Failed(error) => json!({
            "status": "diagnostic", "verified_work": null, "diagnostic": diagnostic(error)
        }),
        ReplayResult::Verified { work, publication } => json!({
            "status": "verified",
            "verified_work": work.to_string(),
            "trace": match publication {
                Some(Ok((_, name, digest))) => json!({"status": "saved", "name": name, "sha256": digest}),
                Some(Err(error)) => json!({"status": "failed", "diagnostic": diagnostic(error)}),
                None => json!({"status": "not_requested"}),
            },
        }),
    }
}

pub(super) struct Summary<'a> {
    pub sufficient: Option<(usize, &'a str)>,
    pub comparison_status: &'a str,
    pub evidence_status: &'a str,
    pub check_work: u64,
    pub verified_work: u64,
}

pub(super) fn finish(out: &mut impl Write, status: Option<Summary<'_>>) -> Result<(), Diagnostic> {
    let value = status.map(|status| json!({
        "sufficient": status.sufficient.map(|(ordinal, scenario)| json!({"ordinal": ordinal, "scenario": scenario})),
        "comparison": status.comparison_status,
        "evidence": status.evidence_status,
        "check_work": status.check_work.to_string(),
        "verified_replay_work": status.verified_work.to_string(),
    }));
    out.write_all(b"],\"summary\":").map_err(output_error)?;
    serde_json::to_writer(&mut *out, &value).map_err(|error| output_error(error.into()))?;
    writeln!(out, "}}").map_err(output_error)
}
