//! Source navigation never changes the investigation until the user acts.
mod binding;
mod trace;
use super::*;
use crate::editor_index::{Action, Row, cursor_action};
use crate::quality_report::CoverageReport;
pub(crate) use binding::Settings;
use model_workbench_protocol::quality::live::Report as LiveCoverage;
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub(super) enum CoverageLink {
    Live(Weak<LiveCoverage>, usize),
    Saved(Weak<CoverageReport>, usize),
}

impl CoverageLink {
    fn target(&self, state: &AppState) -> Option<String> {
        match self {
            Self::Live(origin, index)
                if origin.ptr_eq(&Arc::downgrade(state.live_coverage.as_ref()?)) =>
            {
                Some(format!("coverage-observation-{index}"))
            }
            Self::Saved(origin, index) => {
                let report = state.coverage_report.as_ref()?;
                (origin.ptr_eq(&Arc::downgrade(report))
                    && report.matches_source(&state.inputs.source))
                .then(|| format!("saved-observation-{index}"))
            }
            _ => None,
        }
    }
}

pub(crate) use trace::{blocked_link, comparison_links, trace_links};

#[derive(Clone, Copy)]
pub(crate) struct Context {
    rows: RwSignal<Arc<Vec<Row>>>,
    cursor: RwSignal<(u32, u32)>,
    selected: RwSignal<Option<Action>>,
    coverage: RwSignal<Option<CoverageLink>>,
    comparison_origin: RwSignal<Weak<serde_json::Value>>,
}

impl Context {
    pub(super) fn new() -> Self {
        Self {
            rows: RwSignal::new(Arc::default()),
            cursor: RwSignal::new((0, 0)),
            selected: RwSignal::new(None),
            coverage: RwSignal::new(None),
            comparison_origin: RwSignal::new(Weak::new()),
        }
    }

    pub(super) fn reset(self, rows: Vec<Row>) {
        self.rows.set(Arc::new(rows));
        let (from, to) = self.cursor.get_untracked();
        self.select(from, to);
    }

    pub(super) fn select(self, from: u32, to: u32) {
        if self.cursor.get_untracked() != (from, to)
            && self.coverage.with_untracked(Option::is_some)
        {
            self.coverage.set(None);
        }
        if self.cursor.get_untracked() != (from, to)
            && self
                .comparison_origin
                .with_untracked(|origin| origin.strong_count() != 0)
        {
            self.comparison_origin.set(Weak::new());
        }
        self.cursor.set((from, to));
        let action = self
            .rows
            .with_untracked(|rows| cursor_action(rows, from, to));
        if self.selected.get_untracked() != action {
            self.selected.set(action);
        }
    }

    pub(super) fn focus_condition(
        self,
        editor: u32,
        source: &str,
        span: std::ops::Range<usize>,
        origin: CoverageLink,
    ) -> Result<(), JsValue> {
        use crate::editor_index::width;
        // Two reports can select the same span without a cursor change.
        self.coverage.set(None);
        bridge::focus_span(editor, source, span.start as f64, span.end as f64)?;
        if let (Some(start), Some(end)) = (source.get(..span.start), source.get(..span.end))
            && !span.is_empty()
            && self.cursor.get_untracked() == (width(start), width(end))
        {
            self.coverage.set(Some(origin));
        }
        Ok(())
    }

    pub(super) fn has_query_inventory(self) -> bool {
        self.rows.with_untracked(|rows| {
            rows.iter()
                .any(|row| matches!(row.action, Action::Query(..)))
        })
    }

    pub(crate) fn has_variable(self, name: &str) -> bool {
        self.rows.with(|rows| {
            rows.iter()
                .any(|r| matches!(&r.action,Action::Variable(v) if v==name))
        })
    }
}

pub(crate) fn focus_variable(name: &str) {
    with(|r| {
        let state = r.state.get_untracked();
        if state.stale() || state.busy {
            return;
        }
        let rows = r.context.rows.get_untracked();
        if let Some(editor) = r.editor
            && let Some(row) = rows
                .iter()
                .find(|r| matches!(&r.action,Action::Variable(v) if v==name))
        {
            let _ = bridge::focus_span(
                editor,
                &state.inputs.source,
                row.name.start.into(),
                row.name.end.into(),
            );
        }
    });
}

pub(crate) fn open_comparison() {
    if let Some(panel) = document().get_element_by_id("compare-panel") {
        let _ = panel.set_attribute("open", "");
    }
    focus("contrast-alternative");
}

pub(crate) fn focus(id: &str) {
    if let Some(e) = document().get_element_by_id(id)
        && let Some(el) = e.dyn_ref::<web_sys::HtmlElement>()
    {
        let _ = el.focus();
        el.scroll_into_view();
    }
}

fn compared(app: &AppState, name: &str) -> bool {
    !app.stale()
        && app.response.as_ref().is_some_and(|reply| {
            let report = &reply["report"];
            report["kind"] == "contrast"
                && report["observables"]
                    .as_array()
                    .is_some_and(|names| names.iter().any(|n| n == name))
        })
}

fn label(action: &Action, app: &AppState) -> Result<String, &'static str> {
    if app.inputs.pin.is_some() {
        return Err("Clear the configuration pin to use source actions.");
    }
    let scenario = &app.inputs.scenario;
    match action {
        Action::Transition(_) => Err("Use the witness links."),
        Action::Binding(_) => Err("Choose a value from the source preview."),
        Action::Query(name, scenario) => Ok(format!("Run {name} in {scenario}")),
        Action::Invariant(name) => {
            if !app
                .properties()
                .iter()
                .any(|q| q.kind == "invariant" && q.property == *name)
            {
                return Err("Choose a scenario that declares this invariant check.");
            }
            Ok(format!("Check coverage of {name} in {scenario}"))
        }
        Action::Variable(name) => {
            if app.inputs.contrast_mode != "behavior" {
                return Err("Switch Compare to Behavior to select variables.");
            }
            app.comparison_choices()?;
            if app.inputs.observables.contains(name) {
                return Ok(if compared(app, name) {
                    "Back to comparison".to_owned()
                } else {
                    format!("Edit comparison settings for {name}")
                });
            }
            if app.inputs.observables.len() >= 16 {
                return Err("Remove a variable before adding another. Compare accepts 16.");
            }
            Ok(format!("Add {name} to Compare"))
        }
    }
}

fn execute(context: Context, state: RwSignal<AppState>) {
    let Some(action) = context.selected.get_untracked() else {
        return;
    };
    let app = state.get_untracked();
    if app.busy || label(&action, &app).is_err() {
        return;
    }
    match action {
        Action::Binding(_) | Action::Transition(_) => (),
        Action::Variable(name) => {
            if compared(&app, &name) {
                focus("compared-variables");
                return;
            }
            if !app.inputs.observables.contains(&name) {
                change_input(|s| s.inputs.observables.push(name), false);
            }
            open_comparison();
        }
        Action::Query(property, scenario) => {
            change_input(
                |s| {
                    s.select_scenario(scenario);
                    s.inputs.property = property;
                },
                false,
            );
            run_operation("check");
            focus("check-evidence");
        }
        Action::Invariant(name) => {
            if app.inputs.property != name {
                change_input(|s| s.inputs.property = name, false);
            }
            run_operation("invariant_coverage");
            focus("branch-coverage-heading");
        }
    }
}

#[component]
pub(crate) fn Actions(state: RwSignal<AppState>) -> impl IntoView {
    let context = expect_context::<Context>();
    view! {
        <div id="source-actions">
        {move || {
            if let Some(origin) = context.coverage.get()
                && state.with(|s| origin.target(s).is_some())
            {
                return view! {
                    <button on:click=move |_| {
                        if let Some(id) = state.with_untracked(|s| origin.target(s)) {
                            focus(&id);
                        }
                    }>"Back to coverage"</button>
                }.into_any();
            }
            let Some(action)=context.selected.get() else {
                return view!{<span>"Select a check, invariant, variable, binding or action in source."</span>}.into_any();
            };
            if let Action::Transition(site)=action {return trace::occurrences(site,state).into_any();}
            if let Action::Binding(binding)=action {return binding::preview(context,state,binding).into_any();}
            let (label,busy,limit)=state.with(|s|(label(&action,s),s.busy,s.inputs.work_limit.clone()));
            let Ok(text)=label else {return view!{<span>{label.unwrap_err()}</span>}.into_any()};
            let variable=matches!(action,Action::Variable(_));
            view!{
                <button disabled=busy on:click=move |_|execute(context,state)>{text}</button>
                {(!variable).then(||view!{<span>{format!("Work limit {limit}")}</span>})}
            }.into_any()
        }}
        </div>
    }
}
