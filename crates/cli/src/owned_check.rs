use std::{io::Write, path::PathBuf};

use model_workbench::{DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind};
use serde_json::{Value, json};

use crate::result_json;

#[cfg(feature = "owned-structural-solver")]
mod proof;

pub(crate) struct Request {
    pub model: PathBuf,
    pub scenario: String,
    pub property: String,
    pub work_limit: Option<u64>,
    pub json: bool,
    pub proof_out: Option<PathBuf>,
    pub proof_work_limit: Option<u64>,
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let mut report = json!({
        "schema": "model-workbench/owned-structural-check/v1",
        "engine": result_json::engine(),
        "source_sha256": null,
        "model": null,
        "scenario": request.scenario,
        "property": request.property,
        "outcome": null,
        "evidence_basis": null,
        "expected": null,
        "judgement": null,
        "work_limit": limit.to_string(),
        "target": null,
        "facts": null,
        "verification": null,
        "instance": null,
        "diagnostic": null,
    });
    if request.proof_out.is_some() {
        report["proof"] = json!({"status": "unavailable", "work_limit":
            request.proof_work_limit.unwrap_or(DEFAULT_WORK_LIMIT).to_string()});
    }
    let result = check(&request, limit, &mut report);
    if request.json {
        if let Err(error) = &result {
            report["diagnostic"] = result_json::diagnostic(error);
        }
        writeln!(out, "{report}").map_err(crate::output_error)?;
    } else if report["outcome"].is_string() {
        writeln!(
            out,
            "{} ({})",
            report["outcome"].as_str().unwrap_or_default(),
            report["evidence_basis"].as_str().unwrap_or_default()
        )
        .map_err(crate::output_error)?;
        if let Some(expected) = report["expected"].as_str() {
            writeln!(
                out,
                "expected {expected} ({})",
                report["judgement"].as_str().unwrap_or("unresolved")
            )
            .map_err(crate::output_error)?;
        }
        if let Some(status) = report["proof"]["status"].as_str() {
            writeln!(out, "proof={status}").map_err(crate::output_error)?;
        }
        if !report["instance"].is_null() {
            writeln!(out, "configuration {}", report["instance"]).map_err(crate::output_error)?;
        }
    }
    result
}

#[cfg(not(feature = "owned-structural-solver"))]
fn check(request: &Request, _limit: u64, _report: &mut Value) -> Result<u8, Diagnostic> {
    let _ = &request.model;
    Err(unsupported(
        "--solver owned requires a CLI build with the owned-structural-solver feature",
    ))
}

#[cfg(feature = "owned-structural-solver")]
fn check(request: &Request, limit: u64, report: &mut Value) -> Result<u8, Diagnostic> {
    use model_workbench::{Outcome, describe, satisfiability};
    use satisfiability::{OwnedStructuralAnswer, StructuralPhaseWork};

    let mut digest = None;
    let document = result_json::source(&request.model, Some(&mut digest));
    report["source_sha256"] = json!(digest);
    let document = document?;
    let model = describe(&document)?;
    let expectation = model
        .queries
        .iter()
        .find(|query| query.scenario == request.scenario && query.property == request.property)
        .and_then(|query| query.expectation);
    report["model"] = json!(model.model);
    report["expected"] = json!(expectation.map(|expected| expected.word()));
    let (answer, evidence) =
        satisfiability::check_owned(&document, &request.scenario, &request.property, limit)?;
    let (word, basis, outcome) = match answer {
        OwnedStructuralAnswer::Match { .. } => (
            "instance_found",
            "typed_target_witness",
            Some(Outcome::InstanceFound),
        ),
        OwnedStructuralAnswer::Violation { .. } => (
            "violation",
            "typed_target_witness",
            Some(Outcome::Violation),
        ),
        OwnedStructuralAnswer::Holds => (
            "holds",
            "solver_unsat_and_typed_facts_witness",
            Some(Outcome::Holds),
        ),
        OwnedStructuralAnswer::NoMatch => (
            "instance_not_found",
            "solver_unsat_and_typed_facts_witness",
            Some(Outcome::InstanceNotFound),
        ),
        OwnedStructuralAnswer::NoAdmissibleConfiguration => {
            ("no_admissible_configuration", "solver_facts_unsat", None)
        }
        OwnedStructuralAnswer::Cutoff => ("cutoff", "incomplete", Some(Outcome::Cutoff)),
        OwnedStructuralAnswer::LearnedStorageCutoff => (
            "learned_storage_cutoff",
            "incomplete",
            Some(Outcome::Cutoff),
        ),
        OwnedStructuralAnswer::Unsupported => {
            return Err(unsupported(
                "owned solver does not support this structural query",
            ));
        }
    };
    let judgement = outcome.and_then(|outcome| expectation.map(|expected| expected.judge(outcome)));
    let phase = |work: Option<StructuralPhaseWork>| {
        json!(work.map(|work| {
            json!({"limit": work.limit.to_string(), "used": work.used.to_string()})
        }))
    };
    report["outcome"] = json!(word);
    report["evidence_basis"] = json!(basis);
    report["judgement"] = json!(judgement.map(crate::render::judgement));
    report["target"] = phase(evidence.target);
    report["facts"] = phase(evidence.facts);
    report["verification"] = phase(evidence.verification);
    report["instance"] = json!(evidence.instance);
    if let Some(path) = &request.proof_out {
        proof::publish(&document, request, path, &answer, report)?;
    }
    Ok(outcome.map_or(2, |outcome| {
        crate::exit::Status::from_verdict(outcome, judgement).code()
    }))
}

fn unsupported(message: &str) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Unsupported,
        message: message.into(),
        span: None,
    }
}
