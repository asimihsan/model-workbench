//! Explore the current invariant and inspect saved coverage separately.

pub(crate) mod classes;
mod ranking;
use leptos::prelude::*;

use crate::{runtime, state::AppState};

fn arms(arms: &[u8]) -> String {
    if arms.is_empty() {
        return "none".into();
    }
    arms.iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

#[component]
pub(crate) fn CoveragePanel(state: RwSignal<AppState>) -> impl IntoView {
    let selected = move |kind: &str| {
        state.with(|s| {
            s.description.as_ref().is_some_and(|d| {
                d.queries.iter().any(|q| {
                    q.scenario == s.inputs.scenario
                        && q.property == s.inputs.property
                        && q.kind == kind
                })
            })
        })
    };
    let is_temporal = Memo::new(move |_| selected("temporal"));
    let temporal = move || is_temporal.get();
    let invariant = Memo::new(move |_| selected("invariant"));
    let eligible = move || temporal() || selected("invariant");
    view! {
        <section class="artifacts" aria-labelledby="branch-coverage-heading">
            <div class="artifact-intro">
                <h2 id="branch-coverage-heading" tabindex="-1">{move || if temporal() {"Response coverage"} else {"Branch coverage"}}</h2>
                <p>{move || if temporal() {"Which actions happened while a response was still due? Check one response clause with the current work limit."} else {"Explore the selected state invariant and its actions with the current work limit. Coverage uses labeled exploration."}}</p>
            </div>
            <button id="run-coverage" disabled=move || state.with(|s| s.busy) || !eligible()
                on:click=move |_| runtime::run_operation(if temporal() {"pending_coverage"} else {"invariant_coverage"})>"Check coverage"</button>
            {move || (!eligible()).then(||view! {<p>"Choose a state invariant or a temporal response to check coverage."</p>})}
            {move || state.with(|s| s.live_coverage.as_ref().map(|report| live_results(report, &s.inputs.source)))}

            {move || temporal().then(||view!{
                {move || state.with(|s|s.pending_error.clone().map(|message|view!{<p>{message}</p>}))}
                {move || state.with(|s|s.pending_coverage.as_deref().map(pending_results))}
                <h3>"When does fairness require an action to run?"</h3>
                <p>"Read the selected scenario’s fairness rules, including inherited assumptions. This uses the current configuration and work limit. It does not check progress."</p>
                <button disabled=move || state.with(|s|s.busy || !s.inputs.pin_compatible())
                    on:click=move |_|runtime::run_operation("inspect_fairness")>"Inspect fairness assumptions"</button>
                {move || state.with(|s|s.assumptions.as_deref().map(|result| {
                    let lines = match result {
                        Ok(lines)=> lines.clone(),
                        Err(message)=> vec![message.clone()],
                    };
                    view!{<ul id="assumption-report">{lines.into_iter().map(|line|view!{<li>{line}</li>}).collect_view()}</ul>}
                }))}
                <h3 id="relaxation-heading" tabindex="-1">"Which assumptions does progress need?"</h3>
                <p id="relaxation-scope">"Use the current scenario and pin with exhaustive defaults. Structural search settings do not apply. Drop each labeled rule separately and try weak fairness for each labeled strong rule. This leaves your source unchanged. No combinations are tested. Checks and replay share your work limit. Inspection has a separate limit of 5,000,000 units."</p>
                <button id="relax-fairness" aria-describedby="relaxation-scope" disabled=move || state.with(|s|s.busy || !s.inputs.pin_compatible())
                    on:click=move |_|runtime::run_operation("relax_fairness")>"Test one assumption at a time"</button>
                {move || state.with(|s|s.relaxations.clone().map(|results|crate::relaxation::panel(results,s.busy)))}
                <h3 id="progress-heading" tabindex="-1">"Which scenarios guarantee progress?"</h3>
                <p id="progress-scope">{move || state.with(|s|match crate::progress_comparison::names(s){
                    Ok(names)=>format!("Compare {} in source order for {}. This shortcut matches scope and fixed bindings. It uses exhaustive defaults and the current pin, ignoring structural search settings. Checks and replay share the work limit.", names.join(", "), s.inputs.property),
                    Err(message)=>message.into(),
                })}</p>
                <ranking::Ranking state=state />
                <button id="compare-progress" aria-describedby="progress-scope" disabled=move || state.with(|s|s.busy || !s.inputs.pin_compatible() || crate::progress_comparison::names(s).is_err() || ranking::issue(s).is_some())
                    on:click=move |_|runtime::run_operation("compare_fairness")>"Check progress across scenarios"</button>
                {move || state.with(|s|s.comparison_lines.as_deref().map(|lines|view!{
                    <ul id="progress-comparison" tabindex="-1" aria-labelledby="progress-heading">{lines.iter().map(|line|{
                        let action=line.violation.as_ref().map(|name|progress_action(s,name));
                        view!{<li>{line.text.clone()}{action}</li>}
                    }).collect_view()}</ul>
                }))}
            })}
            <div class="artifact-intro">
                <h3>"What can affect this property?"</h3>
                <p>"Inspect possible reads and writes for the selected scenario. This uses the source and work limit, ignoring pins and solver settings. Use coverage to see what ran."</p>
                <button disabled=move || state.with(|s|s.busy || s.inputs.property.is_empty() || s.inputs.scenario.is_empty())
                    on:click=move |_|runtime::run_operation("inspect_property")>"Inspect dependencies"</button>
                {move || state.with(|s|s.inspection.as_deref().map(|result| {
                    let lines = match result {
                        Ok(report)=> report.lines.clone(),
                        Err(message)=> vec![message.clone()],
                    };
                    view!{<ul id="dependency-report">{lines.into_iter().map(|line|view!{<li>{line}</li>}).collect_view()}</ul>}
                }))}
            </div>
            {move || invariant.get().then(||view!{
                <div class="artifact-intro">
                  <h3 id="reduction-heading">"Which state can the search leave out?"</h3>
                  <p>"Plan to see which variables matter, or run the reduced check directly. Each uses the current work limit separately. Both preserve your current witness."</p>
                  <classes::Groups state=state/>
                  <p id="group-issue" role="status">{move ||state.with(classes::issue)}</p>
                  <div class="button-row"><button id="plan-reduction" disabled=move || state.with(|s|s.busy || s.inputs.pin.is_some() || classes::issue(s).is_some())
                    on:click=move |_|runtime::run_operation("inspect_reduction")>"Plan reduced search"</button>
                  <button id="run-reduction" disabled=move ||state.with(|s|s.busy||s.inputs.pin.is_some()||classes::issue(s).is_some())
                    on:click=move |_|runtime::run_operation("check_reduced_safety")>"Run reduced check"</button></div>
                  {move || state.with(|s|s.inputs.pin.is_some()).then(||view!{<p>"Clear the configuration pin to inspect this scenario."</p>})}
                  {move || state.with(|s|s.reduction.as_deref().map(|result|view!{
                    <ul id="reduction-report" tabindex="-1" aria-labelledby="reduction-heading">{result.lines.iter().map(|line|view!{<li>{line.clone()}</li>}).collect_view()}</ul>
                    {result.trace.is_some().then(||view!{
                        <p>"Replay opens the reduced counterexample in place of the current result."</p>
                        <button id="replay-reduced" disabled=move ||state.with(|s|s.busy) on:click=move |_|runtime::replay_reduced()>"Replay reduced counterexample"</button>
                    })}
                  }))}
                </div>
            })}
            <label class="file-button">
                "Open quality report"
                <input id="coverage-report-file" type="file" accept=".json,application/json"
                    on:change=move |ev| {
                        let input=event_target::<web_sys::HtmlInputElement>(&ev);
                        runtime::open_file(input.files().and_then(|files| files.get(0)), runtime::FileKind::Coverage);
                        input.set_value("");
                    } />
            </label>
            <p role="status" id="coverage-status">{move || state.with(|s| s.coverage_status.clone())}</p>
            {move || {
                let s = state.get();
                let report = s.coverage_report?;
                let view = if !report.matches_source(&s.inputs.source) {
                    view! { <p>"The imported report belongs to an earlier editor source."</p> }.into_any()
                } else {
                    let probes = report.probes.iter().enumerate().map(|(index, probe)| {
                        let title = format!("{} in {} · {}", probe.property, probe.scenario, probe.id);
                        let status = crate::quality_report::status_description(probe.status);
                        let observation = probe.coverage.as_ref().map(|coverage| {
                            let entered = arms(&coverage.entered_arms);
                            let unentered = arms(&coverage.unentered_arms);
                            let description = if coverage.absence_established {
                                "Reported unreachable arms"
                            } else {
                                "Arms unobserved in this check"
                            };
                            let verdict = format!("Saved verdict · {}", coverage.verdict);
                            view! {
                                <p>{verdict}</p>
                                <p>{format!("Observed arms {entered}. {description} {unentered}.")}</p>
                                <button on:click=move |_| runtime::focus_coverage_probe(index)>"Show condition in source"</button>
                            }
                        });
                        view! { <li id=format!("saved-observation-{index}") tabindex="-1"><strong>{title}</strong><p>{status}</p>{observation}</li> }
                    }).collect_view();
                    view! { <ul>{probes}</ul> }.into_any()
                };
                Some(view)
            }}
        </section>
    }
}

fn live_results(
    report: &model_workbench_protocol::quality::live::Report,
    source: &str,
) -> impl IntoView + use<> {
    use model_workbench_protocol::quality::{
        live::{Branches, Construct, Verdict},
        v3::ActionActivityFinding,
    };
    let verdict = match report.verdict {
        Verdict::Holds if report.states.0 == 0 => "No reachable state observed",
        Verdict::Holds => "Holds",
        Verdict::Violation => "Violation · partial coverage",
        Verdict::Cutoff => "Cutoff · partial coverage",
    };
    let title = format!("{} in {} · {verdict}", report.property, report.scenario);
    let stats = format!("{} states · {} work units", report.states.0, report.work.0);
    let branches = match &report.branches {
        Branches::Unsupported { reason } => view! {<p>{format!("Coverage unavailable. {reason}")}</p>}.into_any(),
        Branches::Observed { sites, .. } if sites.is_empty() =>
            view! {<p>"No runtime branches found in this invariant body. Helper functions and guards are outside this measurement."</p>}.into_any(),
        Branches::Observed { sites, exhaustive } => {
            let items = sites.iter().enumerate().map(|(index,site)| {
                let expression = &source[site.start..site.end];
                let preview = expression.chars().take(120).collect::<String>();
                let warning = *exhaustive && site.kind == Construct::Implication && !site.entered[1];
                let arms = site.entered.iter().enumerate().map(|(i, seen)| {
                    let label = match site.kind {
                        Construct::Implication => ["Condition false","Condition true"][i].into(),
                        Construct::Conditional => ["Then","Else"][i].into(),
                        Construct::Match => format!("Arm {}", i+1),
                    };
                    let observation = if *seen {"Observed"} else if *exhaustive {"Never observed"} else {"Unknown"};
                    format!("{label} · {observation}")
                }).collect::<Vec<_>>().join(" / ");
                view! {<li id=format!("coverage-observation-{index}") tabindex="-1"><code>{preview}</code><p>{arms}</p>
                    {warning.then(|| view! {<strong>"This implication was never exercised. Its condition was never observed true."</strong>})}
                    <button on:click=move |_| runtime::focus_live_site(index)>"Show condition in source"</button>
                </li>}
            }).collect_view();
            view! {<ul>{items}</ul>}.into_any()
        }
    };
    let actions = report.actions.rows().iter().map(|row| {
        let status = match row.finding {
            ActionActivityFinding::Changing => "Changed state",
            ActionActivityFinding::EnabledNoChange => "Enabled without a state change",
            ActionActivityFinding::Disabled => "Disabled",
            ActionActivityFinding::Unknown => "Unknown",
        };
        view! { <li>{format!("{} · {status} · {} executions, {} changes", row.action, row.named.0, row.changing.0)}</li> }
    }).collect_view();
    view! {
        <div id="live-coverage" aria-live="polite">
            <h3>{title}</h3><p>{stats}</p>{branches}
            <h3>"Action activity"</h3><ul>{actions}</ul>
        </div>
    }
}

fn pending_results(
    report: &model_workbench_protocol::quality::live::PendingReport,
) -> impl IntoView + use<> {
    use model_workbench_protocol::quality::live::{PendingFinding::*, Verdict};
    let summary = match report.verdict {
        Verdict::Holds if report.exhaustive => "Holds. Exploration complete.",
        Verdict::Holds => "Holds. Action observations are incomplete.",
        Verdict::Violation => "Violation. Exploration stopped early.",
        Verdict::Cutoff => "Work limit reached. The result is unresolved.",
    };
    let rows = report
        .findings()
        .map(|(row, finding)| {
            let label = match finding {
                Observed => "Observed while a response was due",
                OutsideOnly => "Only observed outside a pending response",
                Disabled => "Never executed",
                Unknown => "Unknown. Exploration incomplete",
            };
            let counts = format!(
                "Named edges {} · While pending {} · Resolved {}",
                row.named.0, row.pending.0, row.discharging.0
            );
            let action = row.action.clone();
            view! {<li><strong>{action}</strong>" · "{label}<br/>{counts}</li>}
        })
        .collect_view();
    view! {<section id="pending-results">
        <h3>{format!("{} in {}",report.property,report.scenario)}</h3>
        <p>{summary}" "{format!("{} states · {} work units",report.states.0, report.work.0)}</p>
        <ul>{rows}</ul>
        <p>"Pending counts include each outstanding obligation on an edge. Resolved counts those that the action fulfilled. Seeing an action here does not guarantee that a fair execution takes it."</p>
    </section>}
}

fn progress_action(state: &AppState, name: &str) -> AnyView {
    let open = !state.stale()
        && state.response.as_ref().is_some_and(|response| {
            let report = &response["report"];
            response["ok"] == true
                && !report["witness"].is_null()
                && report["selection"]["scenario"] == name
                && report["selection"]["property"] == state.inputs.property
        });
    if open {
        return view!{<p><a href="#witness-heading">{format!("View open witness for {name}")}</a></p>}.into_any();
    }
    let name = name.to_owned();
    let label = format!("Select {name} in Query");
    let busy = state.busy;
    let advanced = !state.inputs.canonical_keys.trim().is_empty()
        || state.inputs.solver == Some(model_workbench_protocol::check::v2::SolverMode::Owned)
        || state.inputs.execution != "auto"
        || state.inputs.generation != "auto";
    view! {<p>
        <button disabled=busy on:click=move |_|{
            let selected=name.clone();
            runtime::change_input(move |state|state.select_scenario(selected),false);
            runtime::editor::focus("run");
        }>{label}</button>
        {advanced.then_some(" The fresh check uses Advanced settings. Clear canonical keys and return solver, execution and generation to Automatic first.")}
        " Choose Run check, then View witness to inspect a fresh execution."
    </p>}
    .into_any()
}
