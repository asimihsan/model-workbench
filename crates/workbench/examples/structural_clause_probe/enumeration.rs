use std::{ffi::OsStr, io::Write};

use model_workbench::{prepare, satisfiability::enumerate_owned_study};
use serde_json::{Value, json};

pub(super) fn run(
    source: &str,
    scenario: &str,
    property: &str,
    work: &OsStr,
    limit: &OsStr,
    mut output: impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let work = work
        .to_str()
        .ok_or("work allowance must be UTF-8")?
        .parse()?;
    let limit = limit
        .to_str()
        .ok_or("result limit must be UTF-8")?
        .parse()?;
    let document = prepare(source)?;
    let report = enumerate_owned_study(&document, scenario, property, limit, work)?;
    let configurations = report
        .artifacts
        .iter()
        .map(|artifact| serde_json::from_slice::<Value>(artifact))
        .collect::<Result<Vec<_>, _>>()?;
    serde_json::to_writer(
        &mut output,
        &json!({
            "schema": "model-workbench/owned-enumeration-study/v1",
            "revision": option_env!("MODEL_WORKBENCH_REVISION"),
            "source_sha256": document.source_sha256(),
            "scenario": scenario,
            "property": property,
            "work_limit": work.to_string(),
            "status": report.status,
            "search_work": report.search_work,
            "verification_work": report.verification_work,
            "solves": report.solves,
            "blocking_literals": report.blocking_literals,
            "configurations": configurations,
        }),
    )?;
    writeln!(output)?;
    output.flush()?;
    Ok(())
}
