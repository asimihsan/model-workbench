//! Leptos composition; all model operations are delegated to the Worker.
use crate::{
    contrast::ContrastControls,
    guide::ModelGuide,
    quality::CoveragePanel,
    recording::RecordingPanel,
    results::Results,
    runtime::{self, FileKind},
    state::{AppState, SOURCE_LIMIT},
};
use leptos::prelude::*;
use model_workbench_protocol::check::v2::SolverMode;

fn field(name: &'static str, value: String) {
    runtime::change_input(
        move |state| match name {
            "scenario" => state.select_scenario(value),
            "property" => state.inputs.property = value,
            "work" => state.inputs.work_limit = value,
            "solver" => {
                state.inputs.solver = match value.as_str() {
                    "auto" => Some(SolverMode::Auto),
                    "exhaustive" => Some(SolverMode::Exhaustive),
                    "owned" => Some(SolverMode::Owned),
                    _ => None,
                }
            }
            "generation" => state.inputs.generation = value,
            "execution" => state.inputs.execution = value,
            _ => state.inputs.canonical_keys = value,
        },
        false,
    );
}

#[component]
pub(crate) fn App() -> impl IntoView {
    let state = RwSignal::new(AppState::default());
    let editor = NodeRef::<leptos::html::Div>::new();
    let property = NodeRef::<leptos::html::Select>::new();
    runtime::install(state);
    // Browser history can retain tab titles. Only show bundled names there.
    let tab = Memo::new(move |_| {
        state.with(|app| {
            app.catalog
                .iter()
                .find(|example| example.id == app.example_id)
                .map(|example| example.title.clone())
                .unwrap_or_else(|| "Your model".into())
        })
    });
    Effect::new(move |_| document().set_title(&format!("{} — Model Workbench", tab.get())));
    Effect::new(move |_| {
        if let Some(host) = editor.get() {
            runtime::mount_editor(host.as_ref());
        }
    });
    on_cleanup(runtime::dispose);
    let pin_conflicts = move || state.with(|app| !app.inputs.pin_compatible());
    view! {
        <header class="site-header">
            <a class="brand" href="../">"Model Workbench"</a>
            <nav aria-label="Main navigation"><a href="../docs/">"Documentation"</a><a href="../docs/tutorial/">"Tutorial"</a></nav>
        </header>
        <main class="workbench">
            <div class="page-intro"><div><h1>"Explore a finite model"</h1><p>{move || {let s=state.get();s.catalog.iter().find(|e|e.id==s.example_id).map(|e|e.description.clone()).unwrap_or_else(||"Write a model, choose a question, and inspect the evidence.".into())}}</p></div><span class="local-note">"Runs locally in your browser"</span></div>
            <section id="query-bar" tabindex="-1" class="query-bar" aria-label="Choose a model query">
                <div class="model-selection">
                    <label>"Example"<select id="example" prop:value=move || state.get().example_id on:change=move |ev| runtime::load_example(&event_target_value(&ev))>
                        <option value="">"Your model"</option>
                        {move || state.get().catalog.into_iter().map(|entry| view! { <option value=entry.id>{entry.title}</option> }).collect_view()}
                    </select></label>
                    <label class="file-button">
                        "Open model"
                        <input id="source-file" type="file" accept=".model,text/plain" on:change=move |ev| {
                            let input = event_target::<web_sys::HtmlInputElement>(&ev);
                            runtime::open_file(input.files().and_then(|files| files.get(0)), FileKind::Source);
                            input.set_value("");
                        } />
                    </label>
                </div>
                <label>"Scenario"<select id="scenario" prop:value=move || state.get().inputs.scenario on:change=move |ev| field("scenario",event_target_value(&ev))>
                    <option value="">"Choose a scenario"</option>
                    {move || state.get().scenarios().into_iter().map(|name| view! { <option value=name.clone()>{name.clone()}</option> }).collect_view()}
                </select></label>
                <label>"Property"<select id="property" node_ref=property prop:value=move || state.get().inputs.property on:change=move |ev| field("property",event_target_value(&ev))>
                    <option value="">"Choose a property"</option>
                    {move || state.get().properties().into_iter().map(|query| view! { <option value=query.property.clone()>{format!("{} · {}",query.property,query.kind)}</option> }).collect_view()}
                </select></label>
                <div class="run-controls"><button id="run" class="primary" aria-describedby=move || pin_conflicts().then_some("pin-conflict-message") disabled=move || { let s=state.get(); s.busy || s.description.is_none() || s.inputs.scenario.is_empty() || s.inputs.property.is_empty() || !s.inputs.pin_compatible() } on:click=move |_| runtime::run_operation("check")>"Run check"</button>
                <button id="cancel" disabled=move || !state.get().busy on:click=move |_| runtime::cancel()>"Cancel"</button></div>
                <Show when=move || state.with(|s| s.retry_choices && !s.busy)>
                    <button aria-describedby="transport-status" on:click=move |_| {
                        runtime::refresh_choices();
                        if let Some(select) = property.get_untracked() {
                            let _ = select.focus();
                        }
                    }>"Retry loading choices"</button>
                </Show>
                <div class="pin-conflict" class:active=pin_conflicts>
                    <p id="pin-conflict-message" class="stale" role="status">
                        {move || pin_conflicts().then_some("The pinned configuration belongs to a different model source.")}
                    </p>
                    {move || pin_conflicts().then(|| view! {
                        <button on:click=move |_| {
                            runtime::clear_pin();
                            if let Some(select) = property.get_untracked() {
                                let _ = select.focus();
                            }
                        }>"Clear previous configuration"</button>
                    })}
                </div>
            </section>
            <runtime::editor::Settings state=state />
            <runtime::group::GroupChecks state=state />
            <nav class="investigation-links" aria-label="Investigation">
                <a href="#query-bar">"Query"</a>
                <Show when=move || state.with(|s| s.example_id == "fencing")>
                    <a href="#handoff-guide" on:click=move |_| {
                        if let Some(panel) = document().get_element_by_id("handoff-guide") {
                            let _ = panel.set_attribute("open", "");
                        }
                    }>"Lease guide"</a>
                </Show>
                <Show when=move || state.with(|s| s.example_id == "print-shop" && s.inputs.property == "AllOrdersPrinted" &&
                    s.description.as_ref().is_some_and(|d| d.queries.iter().any(|q|
                        q.scenario == s.inputs.scenario && q.property == s.inputs.property && q.kind == "temporal")))>
                    <a href="#relaxation-heading">"Scheduling rules"</a>
                </Show>
                <a href="#source-heading">"Source"</a>
                <a href="#check-evidence">{move || state.with(|s| {
                    if s.response.is_some() && !s.stale() {"View result"} else {"Results"}
                })}</a>
                <a href="#branch-coverage-heading">"Coverage"</a>
                <a href="#compare-heading" on:click=move |_| {
                    if let Some(panel) = document().get_element_by_id("compare-panel") {
                        let _ = panel.set_attribute("open", "");
                    }
                }>"Compare"</a>
                <a href="#artifact-heading">"Configuration and traces"</a>
                <a href="#recording-heading">"Recording"</a>
            </nav>
            <crate::handoff::Handoff state=state />
            <ContrastControls state=state />
            <ModelGuide state=state />
            <details class="advanced"><summary>"Advanced search options"</summary><div class="option-grid">
                <label>"Work limit"<input id="work-limit" type="text" inputmode="numeric" spellcheck="false" prop:value=move || state.get().inputs.work_limit on:input=move |ev| field("work",event_target_value(&ev)) /></label>
                <label>"Verification engine"<select id="solver" prop:value=move || match state.get().inputs.solver {
                    None => "standard", Some(SolverMode::Auto) => "auto", Some(SolverMode::Exhaustive) => "exhaustive", Some(SolverMode::Owned) => "owned",
                } on:change=move |ev| field("solver",event_target_value(&ev))>
                    <option value="auto">"Automatic selection"</option>
                    <option value="exhaustive">"Require exhaustive"</option><option value="owned">"Require owned solver"</option>
                    <option value="standard">"Legacy exhaustive report"</option>
                </select></label>
                <label>"Structural generation"<select id="generation" prop:value=move || state.get().inputs.generation on:change=move |ev| field("generation",event_target_value(&ev))><option value="auto">"Automatic"</option><option value="generic">"Generic"</option><option value="structured">"Require structured"</option><option value="projected">"Project unread constants"</option></select></label>
                <label>"Execution"<select id="execution" prop:value=move || state.get().inputs.execution on:change=move |ev| field("execution",event_target_value(&ev))><option value="auto">"Automatic"</option><option value="enumerate">"Enumerate"</option></select></label>
                <label>"Canonical keys"<input id="canonical-keys" type="text" placeholder="name,version" prop:value=move || state.get().inputs.canonical_keys on:input=move |ev| field("canonical",event_target_value(&ev)) /></label>
            </div><p>"Project unread constants checks one value for each unused constant in a structural query. Clear pins and canonical keys first. A cutoff always means incomplete exploration."</p></details>
            <Show when=move || state.with(|s| s.example_id == "packages"
                && s.inputs.scenario == "inferred" && s.inputs.property == "VersionClash"
                && s.inputs.pin.is_none() && s.inputs.generation != "projected"
                && s.inputs.solver != Some(SolverMode::Owned))>
                <p>"Two versions can share a package name. Use both fields as canonical keys to group catalogs that differ only in anonymous package identities."</p>
                <button disabled=move || state.with(|s| s.busy || s.inputs.canonical_keys == "name,version")
                    on:click=move |_| field("canonical", "name,version".into())>"Use name and version"</button>
            </Show>
            <Show when=move || state.with(|s| !s.inputs.canonical_keys.trim().is_empty())>
                <p class="muted" style="overflow-wrap:anywhere">
                    "Canonical keys requested for structural checks: "{move || state.get().inputs.canonical_keys}
                </p>
                <button disabled=move || state.with(|s| s.busy) on:click=move |_| {
                    field("canonical", String::new());
                    if let Some(select) = property.get_untracked() {
                        let _ = select.focus();
                    }
                }>"Clear canonical keys"</button>
            </Show>
            <div class="status-strip" role="status" aria-live="polite"><span class="status-dot" class:running=move || state.get().busy></span><span id="transport-status">{move || state.get().status}</span></div>
            <CoveragePanel state=state />
            <div class="workspace-grid">
                <section class="source-panel" aria-labelledby="source-heading">
                    <div class="panel-heading"><div><h2 id="source-heading" tabindex="-1">"Model source"</h2><span class="source-size" class:over-limit=move || {state.get().inputs.source.len()>SOURCE_LIMIT}>{move || format!("{} / {} bytes",state.get().inputs.source.len(),SOURCE_LIMIT)}</span></div>
                    <div class="editor-actions"><button on:click=move |_| runtime::refresh_choices()>"Refresh choices"</button><button on:click=move |_| runtime::download("source")>"Save source"</button></div></div>
                    <div id="source-hint" class="source-hint"><span>"Alt + Enter uses the source action at the cursor. ⌘/Ctrl + Enter runs the toolbar check."</span></div>
                    <div class="source-editor" id="source-editor" node_ref=editor></div>
                    <runtime::editor::Actions state=state />
                </section>
                <section id="check-evidence" tabindex="-1" class="evidence-panel" aria-label="Check results and evidence"><crate::results::ReturnWitness state=state /><Results state=state /></section>
            </div>
            <section class="artifacts" aria-labelledby="artifact-heading"><div class="artifact-intro"><h2 id="artifact-heading" tabindex="-1">"Keep a configuration or replay a trace"</h2><p>"Files stay local. Imported artifacts are validated by the engine when you use them."</p></div>
                <div class="artifact-columns"><div><h3>"Configuration"</h3><p id="pin-status">{move || {let s=state.get();if s.inputs.pin.is_none(){"No configuration pinned. A check may generate one."}else if !s.inputs.pin_compatible(){"Pinned configuration belongs to an earlier source. Clear it or reopen a compatible file."}else{"Configuration pinned. The next check uses this exact assignment."}}}</p>
                    <div class="button-row"><label class="file-button">"Open configuration"<input id="instance-file" type="file" accept=".json,application/json" on:change=move |ev| {let input=event_target::<web_sys::HtmlInputElement>(&ev);runtime::open_file(input.files().and_then(|files|files.get(0)),FileKind::Configuration);input.set_value("");} /></label><button id="use-configuration" disabled=move || !state.get().has_evidence("instance_artifact") on:click=move |_| runtime::use_configuration()>"Use configuration"</button><button id="clear-pin" disabled=move || state.get().inputs.pin.is_none() on:click=move |_| runtime::clear_pin()>"Clear pin"</button><button id="save-configuration" disabled=move || !state.get().has_evidence("instance_artifact") on:click=move |_| runtime::download("configuration")>"Save configuration"</button></div>
                </div><div><h3>"Trace"</h3><p id="trace-status">{move || {let s=state.get();if let Some(trace)=s.inputs.trace{if trace.source_at_load!=s.inputs.source{"Loaded trace belongs to an earlier source. Open a compatible trace."}else{"A local trace is loaded for replay."}}else{"Run a check that returns a witness, or open a saved trace."}}}</p>
                    <div class="button-row"><label class="file-button">"Open trace"<input id="trace-file" type="file" accept=".json,application/json" on:change=move |ev| {let input=event_target::<web_sys::HtmlInputElement>(&ev);runtime::open_file(input.files().and_then(|files|files.get(0)),FileKind::Trace);input.set_value("");} /></label><button id="replay" disabled=move || {let s=state.get();s.busy || !s.trace_available()} on:click=move |_| runtime::run_operation("replay")>"Replay trace"</button><button id="save-trace" disabled=move || {let s=state.get();!s.trace_available()} on:click=move |_| runtime::download("trace")>"Save trace"</button></div>
                </div></div>
            </section>
            <RecordingPanel state=state />
            <footer class="workbench-footer"><span>"Exhaustive results apply to the chosen finite scope and stated assumptions."</span><a href="../docs/reference/">"Understand verdicts and limits"</a><a href="notices/mermaid.txt">"Mermaid license"</a><a href="notices/rust.txt">"Rust dependency notices"</a><a href="notices/rust-stdlib.html">"Rust standard-library notices"</a></footer>
        </main>
    }
}
