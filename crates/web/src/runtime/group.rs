//! Run one bounded request at a time. Publish only a complete set of summaries.
use super::*;
use crate::state::{GroupRow as Row, Query};
use model_workbench_protocol::wire::WireReply;
use std::sync::Arc;

pub(super) struct Run {
    share: bool,
    shared_groups: usize,
    queries: Vec<Query>,
    rows: Vec<Row>,
    baseline: Option<crate::group_inputs::Baseline>,
}

enum Scope {
    All,
    Scenario,
    Property,
}

fn start(scope: Scope, share: bool) {
    with(|runtime| {
        let snapshot = runtime.state.get_untracked();
        if snapshot.busy {
            return;
        }
        let Some(description) = &snapshot.description else {
            return;
        };
        let inputs = &snapshot.inputs;
        let queries: Vec<_> = description
            .queries
            .iter()
            .filter(|q| match scope {
                Scope::All => true,
                Scope::Scenario => q.scenario == inputs.scenario,
                Scope::Property => q.property == inputs.property,
            })
            .take(33)
            .cloned()
            .collect();
        runtime.state.update(|s| s.group = None);
        let problem = if description.queries.is_empty() {
            Some("Add a check or find declaration to the model before running a group.")
        } else if !runtime.context.has_query_inventory() {
            Some(
                "Could not confirm all declared checks against the source. Choose Refresh choices.",
            )
        } else if inputs.solver.is_none() {
            Some(
                "Under Verification engine, choose Automatic selection instead of Legacy exhaustive report.",
            )
        } else if !(1..=32).contains(&queries.len()) {
            Some("Choose a group with 1 to 32 declared checks.")
        } else if inputs.pin.is_some()
            || !inputs.canonical_keys.trim().is_empty()
            || inputs.execution != "auto"
            || inputs.generation != "auto"
        {
            Some(
                "Clear the pin and canonical keys and select automatic generation and execution for grouped checks.",
            )
        } else if !inputs
            .work_limit
            .parse::<u64>()
            .is_ok_and(|n| n <= 5_000_000)
        {
            Some("Set a work limit of at most 5000000 per check.")
        } else {
            None
        };
        if let Some(message) = problem {
            runtime.state.update(|s| s.status = message.into());
            return;
        }
        runtime.debounce.take();
        Run {
            share,
            shared_groups: 0,
            baseline: (matches!(scope, Scope::Property) && queries.len() > 1)
                .then(Default::default),
            queries,
            rows: Vec::new(),
        }
        .next(runtime);
    })
}

impl Run {
    fn chunk(&self, inputs: &Inputs) -> &[Query] {
        let start = self.rows.len();
        let count = if self.share {
            crate::shared_group::prefix(&self.queries, start, inputs)
        } else {
            1
        };
        &self.queries[start..start + count]
    }

    fn inputs(&self, snapshot: &AppState) -> Inputs {
        let q = &self.queries[self.rows.len()];
        Inputs {
            scenario: q.scenario.clone(),
            property: q.property.clone(),
            ..snapshot.inputs.clone()
        }
    }

    fn next(self, runtime: &mut Runtime) {
        if self.rows.len() == self.queries.len() {
            runtime.state.update(|s| {
                s.busy = false;
                s.status = format!(
                    "Received {} results. Review each outcome below.",
                    self.rows.len()
                );
                if self.share {
                    s.status
                        .push_str(&format!(" Shared safety groups: {}.", self.shared_groups));
                }
                s.group = Some(Arc::new(self.rows));
            });
            return;
        }
        let snapshot = runtime.state.get_untracked();
        let inputs = self.inputs(&snapshot);
        let chunk = self.chunk(&inputs);
        let request = if chunk.len() > 1 {
            crate::shared_group::request(chunk, &inputs).map_err(str::to_owned)
        } else {
            inputs.request("check", None)
        };
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                runtime.state.update(|s| {
                    s.busy = false;
                    s.status = error;
                });
                return;
            }
        };
        let status = if chunk.len() > 1 {
            format!(
                "Checking {}–{} of {} · {}",
                self.rows.len() + 1,
                self.rows.len() + chunk.len(),
                self.queries.len(),
                inputs.scenario
            )
        } else {
            format!(
                "Checking {} of {} · {} · {}",
                self.rows.len() + 1,
                self.queries.len(),
                inputs.scenario,
                inputs.property
            )
        };
        match runtime.dispatch("group", request, snapshot, |s| s.status = status) {
            Err(error) => runtime.fail(&error),
            Ok(()) => runtime.pending.as_mut().expect("dispatched group").group = Some(self),
        }
    }

    fn label(
        &self,
        runtime: &Runtime,
        response: &serde_json::Value,
        summary: bool,
    ) -> Option<String> {
        match response["ok"].as_bool()? {
            false if response.get("report").is_none() && response["error"]["kind"].is_string() => {
                Some(format!(
                    "Unresolved — {}",
                    response["error"]["message"].as_str()?
                ))
            }
            true if response.get("error").is_none() => {
                let snapshot = runtime.state.get_untracked();
                let inputs = self.inputs(&snapshot);
                let project = if summary {
                    crate::verified_report::summary
                } else {
                    crate::verified_report::read
                };
                let report = project(
                    &response["report"],
                    &inputs,
                    self.queries[self.rows.len()].expectation,
                )?;
                runtime.context.settings_at_check(
                    &inputs,
                    snapshot.description.as_ref()?,
                    &report,
                )?;
                let verdict = crate::results::CheckOutcome::read(&report)?.label();
                Some(match report["expectation_note"].as_str() {
                    Some(note) => format!("{verdict} · {note}"),
                    None => verdict.into(),
                })
            }
            _ => None,
        }
    }
}

pub(super) fn accept(runtime: &mut Runtime, run: Option<Run>, response: serde_json::Value) {
    let Some(mut run) = run else {
        runtime.fail("Missing group request.");
        return;
    };
    let snapshot = runtime.state.get_untracked();
    let chunk = run.chunk(&snapshot.inputs);
    let summary = chunk.len() > 1;
    let replies = if summary {
        let Some(reply) = crate::shared_group::decode(&response) else {
            runtime.fail("Invalid or incomplete safety group. Discarded all group results.");
            return;
        };
        match reply {
            WireReply::Failure { error, .. } => {
                let reason: String = error.message().chars().take(512).collect();
                let kind =
                    serde_json::to_value(error.kind()).expect("diagnostic kind is a JSON tag");
                let kind = kind.as_str().expect("diagnostic kind is a string tag");
                runtime.state.update(|s| {
                    s.busy = false;
                    s.status = format!("Group unresolved ({kind}). {reason} No results published. Turn off sharing to run checks individually.");
                });
                return;
            }
            WireReply::Success { report, .. } => {
                let shared = report.shared_groups.0 == 1;
                let Some(replies) = crate::shared_group::replies(report, chunk, &snapshot.inputs)
                else {
                    runtime
                        .fail("Invalid or incomplete safety group. Discarded all group results.");
                    return;
                };
                run.shared_groups += usize::from(shared);
                replies
            }
        }
    } else {
        vec![response]
    };
    for response in replies {
        let Some(label) = run.label(runtime, &response, summary) else {
            runtime.fail("Invalid group response. Discarded all group results.");
            return;
        };
        let changes = run
            .baseline
            .as_mut()
            .map(|baseline| {
                baseline.describe(
                    run.rows.is_empty(),
                    response["report"]["result"].get("selection"),
                )
            })
            .unwrap_or_default();
        run.rows.push(Row {
            changes,
            query: run.queries[run.rows.len()].clone(),
            label,
        });
    }
    run.next(runtime);
}

#[component]
pub(crate) fn GroupChecks(state: RwSignal<AppState>) -> impl IntoView {
    let share = RwSignal::new(cfg!(feature = "shared-safety-study"));
    let disabled = move || state.with(|s| s.busy || s.description.is_none());
    view! {
        <details id="group-checks">
            <summary>"Run a group of checks"</summary>
            <p>"Run up to 32 declared checks in order. Each gets the selected work limit (maximum 5,000,000). Cancel discards the group. Rerun one check to replace the list with its evidence."</p>
            {cfg!(feature="shared-safety-study").then(||view!{
                <label class="share-safety"><input type="checkbox" id="share-safety" disabled=disabled
                    prop:checked=move ||share.get() on:change=move |ev|share.set(event_target_checked(&ev))/>
                    "Share exploration across compatible safety checks"
                </label>
            })}
            <div class="button-row">
                <button disabled=disabled on:click=move |_|start(Scope::All,share.get_untracked())>"All declared checks"</button>
                <button disabled=disabled on:click=move |_|start(Scope::Scenario,share.get_untracked())>"This scenario"</button>
                <button disabled=disabled on:click=move |_|start(Scope::Property,share.get_untracked())>"This property across scenarios"</button>
            </div>
            {move || state.with(|s|s.group.clone()).map(|rows|view!{
                <ol>{rows.iter().map(|row|{
                    let query=row.query.clone();
                    let title=format!("{} · {} — {}",query.scenario,query.property,row.label);
                    view!{<li>{title}
                    {row.changes.iter().cloned().map(|line|view!{<div class="input-change">{line}</div>}).collect_view()}
                    " "<button disabled=disabled on:click=move |_|{
                        change_input(|s|{
                            s.inputs.scenario=query.scenario.clone();
                            s.inputs.property=query.property.clone();
                        },false);
                        run_operation("check");
                        editor::focus("check-evidence");
                    }>"Rerun to inspect"</button></li>}
                }).collect_view()}</ol>
            })}
        </details>
    }
}
