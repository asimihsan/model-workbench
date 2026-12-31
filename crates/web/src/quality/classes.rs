//! Proposals are local to Coverage. Only the worker can certify a group.
use super::*;
use model_workbench_protocol::{Scope, reduced_safety::AtomClass};

pub(crate) fn request(groups: &Scope) -> Vec<AtomClass<'_>> {
    groups
        .iter()
        .map(|(sort, members)| AtomClass {
            sort: sort.as_str().into(),
            members: members.iter().map(|m| m.as_str().into()).collect(),
        })
        .collect()
}

pub(crate) fn matches(groups: &Scope, actual: &[AtomClass<'_>]) -> bool {
    groups.len() == actual.len()
        && groups.iter().zip(actual).all(|((sort, members), class)| {
            sort == class.sort.as_ref() && members.as_slice() == class.members.as_slice()
        })
}

pub(crate) fn issue(s: &AppState) -> Option<String> {
    let mut swaps = 0;
    for (sort, members) in &s.proposals {
        if members.len() < 2 {
            return Some(format!("Choose another {sort} or clear this group."));
        }
        swaps += members.len() - 1;
    }
    (swaps > 16).then(|| {
        format!("These groups need {swaps} adjacent swaps. Remove some members to stay within 16.")
    })
}

fn toggle(state: RwSignal<AppState>, sort: &str, member: &str) {
    state.update(|s| {
        if s.busy {
            return;
        }
        let Some(choices) = s.reduction_choices.get(sort) else {
            return;
        };
        let current = s.proposals.get(sort);
        let selected: Vec<_> = choices
            .iter()
            .filter(|name| current.is_some_and(|v| v.contains(name)) != (*name == member))
            .cloned()
            .collect();
        if selected.is_empty() {
            s.proposals.remove(sort);
        } else {
            s.proposals.insert(sort.to_string(), selected);
        }
        s.reduction = None;
        s.status = "Identity choices changed. Plan or run the reduced check again.".into();
    });
}

const PAGE: usize = 32;

fn window(choices: &Scope, offset: usize) -> impl Iterator<Item = (&String, &[String])> {
    let mut start = 0;
    choices.iter().filter_map(move |(sort, values)| {
        let first = offset.saturating_sub(start);
        let end = (offset + PAGE).saturating_sub(start).min(values.len());
        start += values.len();
        (first < end).then(|| (sort, &values[first..end]))
    })
}

fn fieldset(state: RwSignal<AppState>, sort: &str, members: &[String]) -> impl IntoView + use<> {
    // A valid source can have a very long enum name and thousands of
    // members. Share the key instead of copying it per checkbox.
    let sort = std::sync::Arc::<str>::from(sort);
    view! {
        <fieldset disabled=move ||state.with(|s|s.busy)><legend>{sort.to_string()}</legend>
            {members.iter().map(|member|{
                let key=sort.clone();
                let name=member.clone();
                let action_key=sort.clone();
                let action_name=name.clone();
                view!{<label><input type="checkbox"
                    prop:checked=move ||state.with(|s|s.proposals.get(key.as_ref()).is_some_and(|v|v.contains(&name)))
                    on:change=move |_|toggle(state,&action_key,&action_name)/>{member.clone()}</label>}
            }).collect_view()}
        </fieldset>
    }
}

#[component]
pub(super) fn Groups(state: RwSignal<AppState>) -> impl IntoView {
    let choices = Memo::new(move |_| state.with(|s| s.reduction_choices.clone()));
    move || {
        let choices = choices.get();
        let open = RwSignal::new(false);
        let offset = RwSignal::new(0usize);
        let total = choices.values().map(Vec::len).sum::<usize>();
        (!choices.is_empty()).then(||view!{
            <details id="identity-groups" on:toggle=move |event|open.set(event_target::<web_sys::Element>(&event).has_attribute("open"))>
              <summary>{move ||state.with(|s|if s.proposals.is_empty(){"Group interchangeable identities (optional)".to_string()}else{format!("Proposed identity groups ({})",s.proposals.len())})}</summary>
              <p>"Select identities that play the same role. Leave anyone named by a special rule separate. Workbench checks whether each proposed swap preserves the model and this invariant."</p>
              {(total>PAGE).then(||view!{
                <div class="button-row">
                    <button disabled=move ||offset.get()==0 on:click=move |_|offset.update(|n|*n=n.saturating_sub(PAGE))>"Previous identities"</button>
                    <span role="status">{move ||format!("{}–{} of {total}",offset.get()+1,(offset.get()+PAGE).min(total))}</span>
                    <button disabled=move ||{offset.get()+PAGE>=total} on:click=move |_|offset.update(|n|if *n+PAGE<total{*n+=PAGE})>"Next identities"</button>
                </div>
              })}
              {move || open.get().then(||window(&choices,offset.get()).map(|(sort,members)|fieldset(state,sort,members)).collect_view())}
              <button disabled=move ||state.with(|s|s.busy || s.proposals.is_empty()) on:click=move |_|state.update(|s|{
                  if !s.busy {
                      s.proposals.clear();
                      s.reduction=None;
                      s.status="All identities are separate again.".into();
                  }
              })>"Clear all groups"</button>
            </details>
        })
    }
}
