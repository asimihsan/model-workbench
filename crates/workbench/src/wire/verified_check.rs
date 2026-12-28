//! Explicit solver selection with the portable v2 result contract.

use model_workbench_protocol::check::v2::{CheckResultV2, SolverMode as RequestedSolver};
use serde_json::{Value as Json, json};

use crate::{
    CheckOptions, Diagnostic, Document, SolverEvidence, SolverMode, check_pinned_with_solver,
    check_with_verified_solver, decode_instance, encode_solver_instance, encode_trace,
};

pub(super) fn execute(
    document: &Document,
    scenario: &str,
    property: &str,
    requested: RequestedSolver,
    instance: Option<&str>,
    options: &CheckOptions,
) -> Result<Json, Diagnostic> {
    let solver = Some(match requested {
        RequestedSolver::Auto => SolverMode::Auto,
        RequestedSolver::Exhaustive => SolverMode::Exhaustive,
        RequestedSolver::Owned => SolverMode::Owned,
    });
    let report = if let Some(instance) = instance {
        check_pinned_with_solver(
            document,
            scenario,
            property,
            &decode_instance(document, instance.as_bytes())?,
            options,
            solver,
        )?
    } else {
        check_with_verified_solver(document, scenario, property, options, solver)?
    };
    let instance_artifact = report
        .instance()
        .map(|_| encode_solver_instance(&report).map(json_text))
        .transpose()?;
    let trace = match &report.evidence {
        SolverEvidence::Exhaustive(check) if check.witness.is_some() => {
            Some(json_text(encode_trace(check)?))
        }
        _ => None,
    };
    Ok(json!({
        "kind": "verified_check",
        "result": CheckResultV2::from(&report),
        "instance_artifact": instance_artifact,
        "trace": trace,
    }))
}

fn json_text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).expect("JSON UTF-8")
}
