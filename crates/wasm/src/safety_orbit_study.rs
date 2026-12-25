//! Private experiment adapter for paired, fresh behavioral checks.

use model_workbench::{Diagnostic, check, check_safety_orbits, encode_trace, prepare};
use serde_json::{Value, json};
use wasm_bindgen::prelude::wasm_bindgen;

/// Compile only into the dedicated study artifact, separate from the wire API.
#[wasm_bindgen]
pub fn check_safety_study(
    source: &str,
    scenario: &str,
    property: &str,
    participant: &str,
    quotient: bool,
    work_limit: u32,
) -> String {
    study(
        source,
        scenario,
        property,
        participant,
        quotient,
        u64::from(work_limit),
    )
    .unwrap_or_else(|error| {
        json!({
            "ok": false,
            "kind": format!("{:?}", error.kind),
            "message": error.message,
        })
    })
    .to_string()
}

fn study(
    source: &str,
    scenario: &str,
    property: &str,
    participant: &str,
    quotient: bool,
    limit: u64,
) -> Result<Value, Diagnostic> {
    let document = prepare(source)?;
    let report = if quotient {
        check_safety_orbits(&document, scenario, property, participant, Some(limit))
    } else {
        check(&document, scenario, property, Some(limit))
    }?;
    let trace = report
        .witness
        .as_ref()
        .map(|_| {
            encode_trace(&report).map(|bytes| String::from_utf8(bytes).expect("trace JSON UTF-8"))
        })
        .transpose()?;
    Ok(json!({
        "ok": true,
        "scenario": report.selection.scenario,
        "property": report.selection.property,
        "outcome": format!("{:?}", report.outcome),
        "coverage": report.coverage,
        "work": report.stats.work.to_string(),
        "states": report.stats.states.to_string(),
        "named_edges": report.stats.named_edges.to_string(),
        "trace": trace,
    }))
}
