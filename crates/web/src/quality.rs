//! Inspect source-bound coverage computed by the native quality command.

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
    view! {
        <section class="artifacts" aria-labelledby="branch-coverage-heading">
            <div class="artifact-intro">
                <h2 id="branch-coverage-heading">"Branch coverage"</h2>
                <p>"Inspect branch results saved by the CLI for the exact model open in the editor."</p>
            </div>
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
                        view! { <li><strong>{title}</strong><p>{status}</p>{observation}</li> }
                    }).collect_view();
                    view! { <ul>{probes}</ul> }.into_any()
                };
                Some(view)
            }}
        </section>
    }
}
