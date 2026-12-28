use std::{
    ffi::OsStr,
    fs::File,
    io::{Read, Write},
};

use model_workbench::{
    INSTANCE_BYTE_LIMIT, prepare,
    satisfiability::{OwnedEnumerationCursor, enumerate_owned_page, enumerate_owned_study},
};
use serde_json::{Value, json};

pub(super) fn run(
    source: &str,
    scenario: &str,
    property: &str,
    work: &OsStr,
    limit: &OsStr,
    after: Option<&OsStr>,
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
    let (report, paging) = if let Some(after) = after {
        let cursor = if after == "-" {
            None
        } else {
            let mut bytes = Vec::new();
            File::open(after)?
                .take(INSTANCE_BYTE_LIMIT as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > INSTANCE_BYTE_LIMIT {
                return Err("owned enumeration cursor exceeds the input byte limit".into());
            }
            Some(serde_json::from_slice::<OwnedEnumerationCursor>(&bytes)?)
        };
        let page =
            enumerate_owned_page(&document, scenario, property, cursor.as_ref(), limit, work)?;
        (page.report, Some((page.prefix_work, page.next_cursor)))
    } else {
        (
            enumerate_owned_study(&document, scenario, property, limit, work)?,
            None,
        )
    };
    let configurations = report
        .artifacts
        .iter()
        .map(|artifact| serde_json::from_slice::<Value>(artifact))
        .collect::<Result<Vec<_>, _>>()?;
    let mut record = json!({
        "schema": "model-workbench/owned-enumeration-study/v2",
        "revision": option_env!("MODEL_WORKBENCH_REVISION"),
        "source_sha256": document.source_sha256(),
        "scenario": scenario,
        "property": property,
        "work_limit": work.to_string(),
        "status": report.status,
        "cutoff": report.cutoff,
        "search_work": report.search_work,
        "verification_work": report.verification_work,
        "proof_work": report.proof_work,
        "solves": report.solves,
        "blocking_literals": report.blocking_literals,
        "configurations": configurations,
    });
    if let Some((prefix_work, next_cursor)) = paging {
        record["schema"] = json!("model-workbench/owned-enumeration-page-study/v2");
        record["prefix_work"] = json!(prefix_work);
        record["next_cursor"] = serde_json::to_value(next_cursor)?;
    }
    serde_json::to_writer(&mut output, &record)?;
    writeln!(output)?;
    output.flush()?;
    Ok(())
}
