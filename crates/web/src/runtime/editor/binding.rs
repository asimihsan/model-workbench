//! The preview belongs to one source revision, literal and selection.
use super::*;
use crate::editor_index::Binding;

pub(super) fn preview(
    context: Context,
    state: RwSignal<AppState>,
    binding: Binding,
) -> impl IntoView {
    let cursor = context.cursor.get();
    let (revision, busy, pin, mixed, active) = state.with(|s| {
        let source = &s.inputs.source;
        (
            s.revision,
            s.busy,
            s.inputs.pin.is_some(),
            source.contains('\r') && source.replace("\r\n", "").contains(['\r', '\n']),
            s.inputs.scenario.clone(),
        )
    });
    if mixed || pin || busy {
        let reason = if mixed {
            "Use LF or uniform CRLF line endings to edit this setting."
        } else if pin {
            "Clear the configuration pin before editing this setting."
        } else {
            "Wait for the current investigation to finish."
        };
        return view! {<span>{reason}</span>}.into_any();
    }
    let affected = if binding.inherited_by.is_empty() {
        "No other scenario inherits this value.".to_owned()
    } else {
        format!("Also changes {}.", binding.inherited_by.join(", "))
    };
    let title = format!(
        "{} · {} = {}",
        binding.owner, binding.constant, binding.current
    );
    let warning = (active != binding.owner)
        .then(|| format!("You are checking {active}. This edits {}.", binding.owner));
    let options = binding
        .choices
        .iter()
        .filter(|v| state.with_untracked(|s| binding.permits(&s.inputs.source, v)))
        .cloned()
        .collect::<Vec<_>>();
    let Some(first) = options.first() else {
        return view! {<span>"The replacement would exceed the model source byte limit."</span>}
            .into_any();
    };
    let choice = RwSignal::new(first.clone());
    let old = binding.current.clone();
    let apply = move |_| {
        let next = choice.get_untracked();
        // A select can survive a reactive rebuild. The displayed option must
        // agree with the preview even when its backing signal was replaced.
        if !document()
            .get_element_by_id("binding-choice")
            .and_then(|element| element.dyn_into::<web_sys::HtmlSelectElement>().ok())
            .is_some_and(|select| select.value() == next)
        {
            state.update(|s| s.status = "Preview changed. Choose the new value again.".into());
            return;
        }
        with(|runtime| {
            let app = state.get_untracked();
            let Some(handle) = runtime.editor else {
                return;
            };
            if app.revision != revision
                || app.busy
                || app.inputs.pin.is_some()
                || context.cursor.get_untracked() != cursor
                || context.selected.get_untracked() != Some(Action::Binding(binding.clone()))
                || !binding.permits(&app.inputs.source, &next)
            {
                return;
            }
            if !matches!(
                bridge::replace_binding(
                    handle,
                    &app.inputs.source,
                    binding.start,
                    &binding.current,
                    &next,
                    cursor.0,
                    cursor.1
                ),
                Ok(true)
            ) {
                state.update(|s| {
                    s.status = "Selection changed. Select the binding again to preview it.".into()
                });
            }
        });
    };
    view!{
        <div id="binding-preview">
            <strong>{title}</strong>
            {warning.map(|message|view!{<p>{message}</p>})}
            <p>{affected}" Changing an assumption can exclude a failure without repairing the design."</p>
            <label>"New value "
                <select id="binding-choice" prop:value=move ||choice.get() on:change=move |ev|choice.set(event_target_value(&ev))>
                    {options.into_iter().map(|v|view!{<option>{v}</option>}).collect_view()}
                </select>
            </label>
            <button id="apply-binding" on:click=apply>{move ||format!("Replace {old} with {}",choice.get())}</button>
            <p>"Run a check to test the change. Undo in the editor with Ctrl or Command + Z."</p>
        </div>
    }.into_any()
}
