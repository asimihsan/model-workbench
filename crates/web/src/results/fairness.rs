//! Explain the recorded loop, even when the toolbar now selects another scenario.
use super::*;
use model_workbench_protocol::{
    contrast::v1::Strength,
    replay_fairness::{Disabling, Explanation, Position},
};

pub(super) fn panel(report: &Report, state: RwSignal<AppState>) -> Option<AnyView> {
    if report["lasso"].is_null() || state.with_untracked(|s| s.stale() || s.busy) {
        return None;
    }
    if report["kind"] == "check" && report["trace"].is_string() {
        return Some(
            view! {
                <button id="explain-fairness" on:click=move |_| runtime::explain_loop()>
                    "Replay and explain fairness"
                </button>
            }
            .into_any(),
        );
    }
    let explanation = Explanation::from_report(report)?;
    let disabling = Disabling::from_report(report, &explanation)?;
    let guards = if let Some(raw) = report.get("guards") {
        Some(state.with_untracked(|s| {
            model_workbench_protocol::replay_guards::Guards::read(
                raw,
                &disabling,
                &s.inputs.source,
                runtime::GUARD_LIMIT,
            )
        })?)
    } else {
        None
    };
    let Disabling::Loop { rules: edges } = disabling;
    let Explanation::Loop {
        loop_start,
        loop_positions,
        grounded_rules,
        rules,
    } = explanation;
    let summary = if grounded_rules == 0 {
        "This loop has no fairness obligations.".to_owned()
    } else {
        format!(
            "Showing {} of {grounded_rules} grounded rules. Enabled means the action can change the state. Counts cover all {loop_positions} loop positions. Position links cover the first {}. A disabling step takes an action from enabled to disabled. Links show up to four such steps per rule.",
            rules.len(),
            loop_positions.min(128)
        )
    };
    let compare = state.with_untracked(|s| {
        s.inputs.pin.is_none()
            && s.inputs.observables.is_empty()
            && report["selection"]["scenario"] == s.inputs.scenario
            && report["selection"]["property"] == s.inputs.property
            && s.description.as_ref().is_some_and(|d| {
                let mut matches = d
                    .queries
                    .iter()
                    .zip(&d.fairness_groups)
                    .filter(|(q, _)| q.property == s.inputs.property)
                    .map(|(_, group)| *group);
                d.queries.len() == d.fairness_groups.len()
                    && s.choices_for_mode("fairness").is_ok()
                    && matches
                        .next()
                        .flatten()
                        .is_some_and(|id| matches.all(|g| g == Some(id)))
            })
    });
    let coverage = guards.as_ref().map(|g| {
        format!(
            "Guard diagnosis used {} of {} additional work units. {}",
            g.work.0,
            g.work_limit.0,
            if g.exhausted {
                "Diagnosis stopped at its work limit. Replay remains valid."
            } else {
                ""
            }
        )
    });
    let mut details = guards.iter().flat_map(|g| g.edges.iter());
    let rows = rules.into_iter().zip(edges).map(|(rule, edges)| {
        let diagnostics=details.by_ref().take(edges.sources.len()).enumerate().filter_map(|(index,edge)|{
            if index>=4{return None;}
            use model_workbench_protocol::replay_guards::Evidence;
            let reason=match &edge.evidence {
                Evidence::FalseGuard{span}=>state.with_untracked(|s|{
                    span.clone().and_then(|range|s.inputs.source.get(range)).map(|text|{
                        let mut chars=text.chars();
                        let excerpt:String=chars.by_ref().take(120).collect();
                        let suffix=if chars.next().is_some(){"…"}else{""};
                        format!("Guard is false · {excerpt}{suffix}")
                    }).unwrap_or_else(||"Guard is false.".into())
                }),
                Evidence::RelationWithoutChangingSuccessor=>"The action relation allows no change of state.".into(),
                Evidence::UnchangedUpdate=>"The update would leave the state unchanged.".into(),
                Evidence::Cutoff=>"The diagnostic work limit was reached.".into(),
                Evidence::Unavailable=>"The reason is unavailable.".into(),
            };
            Some(view!{<p>{format!("After step {} · {reason}",edge.source+1)}</p>})
        }).collect_view();
        let disabling = edges.sources.into_iter().take(4).map(|source| {
            let step = source + 1;
            let name = report["witness"]["steps"][source]["action"].as_str().unwrap_or("?");
            view!{<button on:click=move |_|{
                runtime::select_step(step);
                request_animation_frame(move ||runtime::editor::focus("selected-step"));
            }>{format!("Disabled by step {step} · {name}")}</button>}
        }).collect_view();
        let args=rule.arguments.iter().map(|a|a.value.to_string()).collect::<Vec<_>>().join(", ");
        let kind=match rule.strength {Strength::Weak=>"Weak",Strength::Strong=>"Strong"};
        let reason=if rule.satisfied_count>0 {
            "A changing state pair satisfies this action, even if the step has another name."
        } else if rule.enabled_count==0 {
            "The action is never enabled on the loop."
        } else {
            "The action becomes disabled. Weak fairness allows it to wait forever."
        };
        let links=[(Position::Enabled,"Enabled at state"),(Position::Disabled,"Disabled at state"),(Position::Satisfied,"Satisfied by step")]
            .into_iter().filter_map(|(pos,label)|{
                let offset=rule.positions.iter().position(|p|*p==pos)?;
                let step=loop_start+offset+usize::from(pos==Position::Satisfied);
                Some(view!{<button on:click=move |_|{
                    runtime::select_step(step);
                    request_animation_frame(move ||runtime::editor::focus("selected-step"));
                }>{format!("{label} {step}")}</button>})
            }).collect_view();
        view!{
            <li>
                <strong>{format!("{kind} · {}({args})",rule.action)}</strong>
                <p>{format!("Enabled at {} positions. Satisfied by {} pairs. {reason}",rule.enabled_count,rule.satisfied_count)}</p>
                <div class="step-navigation loop-jumps">{links}{disabling}</div>{diagnostics}
            </li>
        }
    }).collect_view();
    Some(
        view! {
            <section id="replay-fairness" aria-labelledby="fairness-title">
                <h4 id="fairness-title" tabindex="-1">"Why this loop is fair"</h4>
                <p>{summary}</p>{coverage.map(|text|view!{<p>{text}</p>})}
                {compare.then(|| view!{
                    <button id="compare-fairness" on:click=move |_| {
                        if state.with_untracked(|s| s.inputs.contrast_mode != "fairness") {
                            runtime::change_input(|s| s.inputs.contrast_mode = "fairness".into(), false);
                        }
                        runtime::editor::open_comparison();
                    }>"Compare fairness assumptions"</button>
                    <p>"Choose another scenario to run a fresh comparison. Its baseline check may find a different violation."</p>
                })}
                <ul>{rows}</ul>
            </section>
        }
        .into_any(),
    )
}
