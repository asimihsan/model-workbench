// SPDX-License-Identifier: MPL-2.0

//! Explicit batch orchestration over one source-bound engine session.

use model_workbench::wire::Session;
use model_workbench_protocol::{
    check::v2::{
        BatchFilters, SafetyGroupQuery, SolverMode, StudyBatchArguments, StudyBatchRequest,
        StudyBatchRow, StudyRowOutcome, safety_group_prefix,
    },
    tools::batch::{CheckAllToolArguments, CompareScenariosToolArguments},
    wire::{check::CheckRequest, describe::DescribeRequest},
};
use rmcp::model::CallToolResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{present_value, tool_error};

const MAX_ROWS: usize = 32;
const MAX_BATCH_WORK: u64 = 5_000_000;
const MAX_ROW_BYTES: usize = 65_536;

pub fn check_all(input: &CheckAllToolArguments) -> CallToolResult {
    let mut session = Session::default();
    let request = input.describe_request();
    let DescribeRequest::Describe(args) = &request;
    let filters = &args.filters;
    let declaration = reply(&mut session, &request);
    if declaration["ok"] != true {
        return present_value(declaration);
    }
    let report = &declaration["report"];
    let Some(declared) = report["description"]["queries"].as_array() else {
        return tool_error("The engine returned an invalid declaration inventory.");
    };
    let mut selection = report["selection"].clone();
    let selected: Vec<&Value> = if selection.is_null() {
        declared.iter().collect()
    } else {
        let Some(indices) = selection["indices"].as_array() else {
            return tool_error("The engine returned an invalid declaration selection.");
        };
        let Some(selected) = indices
            .iter()
            .map(|index| declared.get(usize::try_from(index.as_u64()?).ok()?))
            .collect::<Option<Vec<_>>>()
        else {
            return tool_error("The engine returned an invalid declaration index.");
        };
        selection = json!({
            "indices": selection["indices"],
            "scenarios": filters.scenarios,
            "properties": filters.properties,
            "missing_combinations": selection["missing_combinations"],
            "missing_examples": selection["missing_examples"],
        });
        selected
    };
    let Some(requests) = selected
        .iter()
        .map(|row| Some(input.row_request(row["scenario"].as_str()?, row["property"].as_str()?)))
        .collect::<Option<Vec<_>>>()
    else {
        return tool_error("The engine returned an invalid declared query.");
    };
    run(
        &mut session,
        requests,
        &selected,
        Some(input.share_safety()),
        selection,
    )
}

pub fn compare_scenarios(input: &CompareScenariosToolArguments) -> CallToolResult {
    run(
        &mut Session::default(),
        input.row_requests().collect(),
        &[],
        None,
        Value::Null,
    )
}

fn run(
    session: &mut Session,
    requests: Vec<CheckRequest<'_>>,
    declared: &[&Value],
    sharing: Option<bool>,
    selection: Value,
) -> CallToolResult {
    let Some(CheckRequest::CheckVerified(first)) = requests.first() else {
        return tool_error("No declared checks matched.");
    };
    let limit = first.options.work_limit.as_ref().map_or(0, |work| work.0);
    if requests.len() > MAX_ROWS || limit.saturating_mul(requests.len() as u64) > MAX_BATCH_WORK {
        return tool_error(
            "Select at most 32 checks and request at most 5000000 total work units.",
        );
    }

    let mut rows = Vec::with_capacity(requests.len());
    let mut remaining = MAX_ROW_BYTES;
    let mut shared_groups = 0u64;
    let mut pending = Vec::new().into_iter();
    let mut baseline = Value::Null;
    for (index, request) in requests.iter().enumerate() {
        let CheckRequest::CheckVerified(query) = request else {
            return tool_error("Invalid batch request.");
        };
        if pending.len() == 0 && sharing == Some(true) && first.solver != SolverMode::Owned {
            let count = safety_group_prefix(declared, index, |row| SafetyGroupQuery {
                scenario: row["scenario"].as_str().unwrap_or_default(),
                property: row["property"].as_str().unwrap_or_default(),
                kind: row["kind"].as_str().unwrap_or_default(),
            });
            let group = &declared[index..index + count];
            if group.len() > 1 {
                let study = reply(
                    session,
                    StudyBatchRequest::StudySafetyBatch(StudyBatchArguments {
                        source: first.source.to_string(),
                        filters: BatchFilters {
                            scenarios: vec![query.scenario.to_string()],
                            properties: group
                                .iter()
                                .filter_map(|row| row["property"].as_str().map(str::to_owned))
                                .collect(),
                        },
                        share_safety: true,
                        include_instances: true,
                        solver: first.solver,
                        work_limit: first.options.work_limit,
                    }),
                );
                if study["ok"] != true {
                    return present_value(study);
                }
                let Some(results) = study["report"]["rows"].as_array() else {
                    return tool_error("The engine returned an invalid shared group.");
                };
                if results.len() != group.len()
                    || results
                        .iter()
                        .zip(group)
                        .any(|(row, expected)| &row["query"] != *expected)
                {
                    return tool_error("The engine returned a different shared group.");
                }
                let Some(count) =
                    study["report"]["shared_groups"]
                        .as_str()
                        .and_then(|value| match value {
                            "0" => Some(0),
                            "1" => Some(1),
                            _ => None,
                        })
                else {
                    return tool_error("The engine returned an invalid shared group count.");
                };
                shared_groups += count;
                let Some(replies) = results.iter().map(single_reply).collect::<Option<Vec<_>>>()
                else {
                    return tool_error("The engine returned an invalid shared group row.");
                };
                pending = replies.into_iter();
            }
        }
        let result = pending.next().unwrap_or_else(|| reply(session, request));
        if result["error"]["limit"] == "output_bytes" {
            return present_value(result);
        }
        let status = if result["ok"] == true {
            if result["report"]["result"]["verdict"] == "cutoff" {
                "cutoff"
            } else {
                "checked"
            }
        } else {
            "diagnostic"
        };
        let query_metadata = declared.get(index).map_or_else(
            || json!({"scenario": query.scenario, "property": query.property}),
            |value| (*value).clone(),
        );
        let mut row = json!({
            "query": query_metadata,
            "status": status,
        });
        if result["ok"] == true {
            row["report"] = result["report"].clone();
        } else {
            row["error"] = result["error"].clone();
        }
        if sharing.is_none() {
            let current = &result["report"]["result"]["selection"];
            if index == 0 {
                baseline = current.clone();
            }
            row["changes"] = changes(&baseline, current);
        }
        let Some(left) = serde_json::to_vec(&row)
            .ok()
            .and_then(|bytes| remaining.checked_sub(bytes.len()))
        else {
            return tool_error("The batch result exceeds its output limit.");
        };
        remaining = left;
        rows.push(row);
    }

    let status = if rows.iter().all(|row| row["status"] == "checked") {
        "checked"
    } else {
        "incomplete"
    };
    let mut report = json!({"status": status, "solver": first.solver, "work_limit": limit.to_string(), "rows": rows});
    if let Some(sharing) = sharing {
        if !selection.is_null() {
            report["selection"] = selection;
        }
        report["share_safety_requested"] = json!(sharing);
        report["shared_groups"] = json!(shared_groups.to_string());
    } else {
        report["baseline"] = json!(first.scenario);
    }
    present_value(json!({"ok":true,"report":report}))
}

fn reply(session: &mut Session, request: impl Serialize) -> Value {
    serde_json::to_string(&request)
        .ok()
        .and_then(|request| serde_json::from_str(&session.execute_json(&request)).ok())
        .unwrap_or_else(|| json!({"ok": false, "error": {"message": "Invalid engine reply."}}))
}

fn single_reply(row: &Value) -> Option<Value> {
    match StudyBatchRow::deserialize(row).ok()?.into_outcome()? {
        StudyRowOutcome::Checked {
            result,
            instance_artifact,
            trace,
        } => Some(json!({
            "ok": true, "report": {
                "kind": "verified_check", "result": result,
                "trace": trace, "instance_artifact": instance_artifact,
            }
        })),
        StudyRowOutcome::Diagnostic(diagnostic) => Some(json!({
            "ok": false, "error": {
                "kind": diagnostic.kind, "message": diagnostic.message,
                "span": diagnostic.span.map(|span| json!({"start": span.start.0, "end": span.end.0})),
            }
        })),
    }
}

fn changes(baseline: &Value, current: &Value) -> Value {
    use std::collections::{BTreeMap, BTreeSet};
    fn scope(selection: &Value) -> Option<BTreeMap<&str, &Value>> {
        Some(
            selection["scope"]
                .as_object()?
                .iter()
                .map(|(name, value)| (name.as_str(), value))
                .collect(),
        )
    }
    fn bindings(selection: &Value) -> Option<BTreeMap<&str, &Value>> {
        selection["bindings"]
            .as_array()?
            .iter()
            .map(|binding| Some((binding["name"].as_str()?, &binding["value"])))
            .collect()
    }
    fn difference<'a>(a: BTreeMap<&'a str, &Value>, b: BTreeMap<&'a str, &Value>) -> Vec<&'a str> {
        a.keys()
            .chain(b.keys())
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|name| a.get(name) != b.get(name))
            .collect()
    }
    match (
        scope(baseline),
        scope(current),
        bindings(baseline),
        bindings(current),
    ) {
        (Some(a), Some(b), Some(c), Some(d)) => {
            json!({"scope": difference(a,b), "bindings": difference(c,d)})
        }
        _ => Value::Null,
    }
}
