//! Optional caller-defined order. Editing ranks leaves the check witness alone.
use crate::{
    progress_comparison::names,
    state::{
        AppState,
        ranking::{Axis, coordinates},
    },
};
use leptos::prelude::*;

pub(super) fn issue(s: &AppState) -> Option<String> {
    coordinates(&s.axes, &names(s).ok()?).err()
}

fn edit(state: RwSignal<AppState>, change: impl FnOnce(&mut Vec<Axis>)) {
    state.update(|s| {
        if s.busy {
            return;
        }
        change(&mut s.axes);
        if s.comparison_lines.take().is_some() {
            s.status = "Ordering changed. Check progress again.".into();
        }
    });
}

#[component]
pub(super) fn Ranking(state: RwSignal<AppState>) -> impl IntoView {
    // Keep text inputs mounted while typing and during worker updates.
    let layout = Memo::new(move |_| {
        state.with(|s| {
            names(s).ok().map(|group| {
                (
                    group.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                    s.axes.len(),
                )
            })
        })
    });
    let busy = move || state.with(|s| s.busy);
    move || {
        layout.get().map(|(group,count)|{
        let size=group.len();
        view!{
            <div id="progress-order">
                <button id="ordering-toggle" disabled=busy on:click=move |_|edit(state,|axes|{
                    if axes.is_empty(){
                        axes.push(Axis::blank(size));
                        request_animation_frame(||{
                            let doc=document();
                            let active=doc.active_element();
                            if active==doc.body().map(Into::into) || active.is_some_and(|el|el.id()=="ordering-toggle"){
                                crate::runtime::editor::focus("order-instructions");
                            }
                        });
                    }else{axes.clear();}
                })>{if count==0{"Order settings to find minima"}else{"Clear ordering"}}</button>
                {(count>0).then(||view!{
                    <p id="order-instructions" tabindex="-1">"Give each scenario a distinct combination of ranks. A setting is lower if it ranks no higher on any axis and lower on at least one. For Fair Lock, try Weak at 0 and Strong at 1 for acquisition fairness."</p>
                    {(0..count).map(|i|{
                        let id=format!("order-axis-{i}");
                        view!{
                            <fieldset>
                                <legend>{format!("Axis {}",i+1)}</legend>
                                <label>"Axis name (optional)"
                                    <input id=id maxlength="48" disabled=busy
                                        prop:value=move ||state.with(|s|s.axes.get(i).map(|a|a.label.clone()).unwrap_or_default())
                                        on:input=move |e|edit(state,|axes|{if let Some(axis)=axes.get_mut(i){axis.label=event_target_value(&e);}})/>
                                </label>
                                {group.iter().enumerate().map(|(row,name)|view!{
                                    <label>{format!("{name} rank")}
                                        <input type="text" inputmode="numeric" maxlength="16" placeholder="0–255" disabled=busy
                                            prop:value=move ||state.with(|s|s.axes.get(i).and_then(|a|a.values.get(row)).cloned().unwrap_or_default())
                                            on:input=move |e|edit(state,|axes|{if let Some(cell)=axes.get_mut(i).and_then(|a|a.values.get_mut(row)){*cell=event_target_value(&e);}})/>
                                    </label>
                                }).collect_view()}
                            </fieldset>
                        }
                    }).collect_view()}
                    <button disabled=move ||{busy() || count>=64} on:click=move |_|edit(state,|axes|axes.push(Axis::blank(size)))>"Add axis"</button>
                    {(count>1).then(||view!{<button disabled=busy on:click=move |_|edit(state,|axes|{axes.pop();})>"Remove last axis"</button>})}
                    <p role="status">{move ||state.with(issue)}</p>
                })}
            </div>
        }
    })
    }
}
