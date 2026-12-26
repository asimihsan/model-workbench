use std::io::{self, Write};

use model_workbench::{BehaviorAssessment, BehaviorPath, ContrastReport};

use super::{behavior_status, render_blockers};
use crate::render::bindings;

pub(super) fn render(
    out: &mut impl Write,
    report: &ContrastReport,
    assessment: &BehaviorAssessment,
) -> io::Result<()> {
    let (path, disposition) = behavior_status(assessment);
    writeln!(
        out,
        "assessment={} path={path} completed_steps={}",
        disposition.unwrap_or("unknown"),
        assessment.completed_steps
    )?;
    if let BehaviorPath::Blocked(block) = &assessment.path {
        writeln!(
            out,
            "blocked call={} source_state={} action={}({})",
            block.call,
            block.source_state,
            block.action,
            bindings(block.arguments.iter())
        )?;
    }
    if let Some(difference) = &assessment.first_difference {
        writeln!(
            out,
            "first_difference state={} changed={} omitted={}",
            difference.state, difference.total_changed, difference.omitted
        )?;
        for change in &difference.changes {
            writeln!(
                out,
                "  variable {:?} baseline={} alternative={}",
                change.name, change.baseline, change.alternative
            )?;
        }
        for name in &difference.omitted_names {
            writeln!(out, "  variable {name:?} values=omitted")?;
        }
    }
    if let Some(observations) = &assessment.observations {
        writeln!(
            out,
            "observable_scope=recorded_schedule compared_states={} scheduled_states={}",
            observations.compared_states, observations.scheduled_states,
        )?;
        for variable in &observations.variables {
            let first = variable
                .first_different_state
                .map(|state| state.to_string());
            let last = variable
                .last_state_differs
                .map_or("unknown", |differs| if differs { "true" } else { "false" });
            writeln!(
                out,
                "  observed {:?} differing_states={} first_different_state={} last_state_differs={last}",
                variable.name,
                variable.differing_states,
                first.as_deref().unwrap_or("none_observed"),
            )?;
            if let Some(change) = &variable.first_difference {
                writeln!(
                    out,
                    "    baseline={} alternative={}",
                    change.baseline, change.alternative
                )?;
            }
        }
    }
    if let Some(difference) = &assessment.first_truth_difference {
        writeln!(
            out,
            "first_truth_difference state={} baseline={} alternative={}",
            difference.state, difference.baseline, difference.alternative
        )?;
    }
    if let Some(state) = assessment.first_false {
        writeln!(out, "alternative_first_false state={state}")?;
    }
    if let (Some(baseline), Some(alternative)) = (
        assessment.final_baseline_truth,
        assessment.final_alternative_truth,
    ) {
        writeln!(
            out,
            "final_truth baseline={baseline} alternative={alternative}"
        )?;
    }
    if let Some(loop_) = &assessment.temporal {
        writeln!(
            out,
            "loop start={} positions={} closed={} trigger={} trigger_truth={} first_response={}",
            loop_.start,
            loop_.positions,
            loop_
                .closed
                .map_or("unknown", |closed| if closed { "true" } else { "false" }),
            loop_.trigger,
            loop_
                .trigger_truth
                .map_or("unknown", |truth| if truth { "true" } else { "false" }),
            loop_
                .first_response
                .map_or_else(|| "none_observed".into(), |state| state.to_string()),
        )?;
        if let Some(difference) = &loop_.closure_difference {
            writeln!(
                out,
                "closure_difference entry_state={} closing_state={} changed={} omitted={}",
                loop_.start, difference.state, difference.total_changed, difference.omitted
            )?;
            for change in &difference.changes {
                writeln!(
                    out,
                    "  variable {:?} entry={} end={}",
                    change.name, change.baseline, change.alternative
                )?;
            }
            for name in &difference.omitted_names {
                writeln!(out, "  variable {name:?} values=omitted")?;
            }
        }
        if let Some(fairness) = &loop_.fairness {
            render_blockers(out, report, fairness)?;
        }
    }
    Ok(())
}
