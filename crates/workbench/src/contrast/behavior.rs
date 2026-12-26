use model_workbench_core as core;
use serde::Serialize;

use crate::{
    Binding, ContrastOptions, Diagnostic, DiagnosticKind, Document, ReplayReport, Value,
    bindings::decode,
    elaborate::{Elaboration, SelectedQuery, Selection},
    queries::no_instance,
    report::{named, selection},
    trace::{decode_call, replay_error, validate_finite_trace_identity},
};

const MAX_SHOWN_CHANGES: usize = 16;
const CHANGE_BYTE_LIMIT: usize = 64 * 1024;

#[derive(Debug, Default)]
pub struct BehaviorAssessment {
    pub path: BehaviorPath,
    pub completed_steps: usize,
    pub first_difference: Option<BehaviorDifference>,
    pub first_truth_difference: Option<BehaviorTruthDifference>,
    pub first_false: Option<usize>,
    pub final_baseline_truth: Option<bool>,
    pub final_alternative_truth: Option<bool>,
}

#[derive(Debug, Default)]
pub enum BehaviorPath {
    #[default]
    Unfinished,
    Completed,
    InitialRejected,
    Blocked(BehaviorBlockedCall),
}

#[derive(Debug, Serialize)]
pub struct BehaviorBlockedCall {
    pub call: usize,
    pub source_state: usize,
    pub action: String,
    pub arguments: Vec<Binding>,
}

#[derive(Debug, Serialize)]
pub struct BehaviorDifference {
    pub state: usize,
    pub total_changed: usize,
    pub omitted: usize,
    pub changes: Vec<BehaviorValueDifference>,
    pub omitted_names: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct BehaviorValueDifference {
    pub name: String,
    pub baseline: Value,
    pub alternative: Value,
}

#[derive(Debug, Serialize)]
pub struct BehaviorTruthDifference {
    pub state: usize,
    pub baseline: bool,
    pub alternative: bool,
}

pub(super) fn preflight<'a>(
    document: &'a Document,
    property: &str,
    baseline: &str,
    alternative: &str,
    options: &ContrastOptions<'_>,
) -> Result<(Elaboration<'a>, Vec<BehaviorValueDifference>), Diagnostic> {
    if options.instance.is_some() {
        return Err(unsupported("behavior contrast requires fixed scenarios"));
    }
    let elaboration = Elaboration::read(document.tree.root())?;
    let a = elaboration.select(baseline, property, Default::default())?;
    let b = elaboration.select(alternative, property, Default::default())?;
    let (model_a, _) = invariant(&a)?;
    let (model_b, _) = invariant(&b)?;
    if a.constants
        .iter()
        .chain(&b.constants)
        .any(|(_, value)| value.is_none())
    {
        return Err(unsupported(
            "behavior contrast requires all constants to be fixed",
        ));
    }
    if a.atoms != b.atoms || a.variables != b.variables || !model_a.same_schedule_layout(model_b) {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            "scenarios have incompatible scope, variable layout, or action signatures",
        ));
    }
    let a = selection(&a, baseline, property);
    let b = selection(&b, alternative, property);
    if let Some(bytes) = options.baseline_trace {
        validate_finite_trace_identity(document, bytes, &a)?;
    }
    let binding_changes = a
        .bindings
        .into_iter()
        .zip(b.bindings)
        .filter_map(|(a, b)| {
            (a.value != b.value).then_some(BehaviorValueDifference {
                name: a.name,
                baseline: a.value,
                alternative: b.value,
            })
        })
        .collect();
    Ok((elaboration, binding_changes))
}

fn invariant(selected: &Selection) -> Result<(&core::CheckedTemplate, &core::Query), Diagnostic> {
    match &selected.plan {
        SelectedQuery::Behavior {
            model,
            query: query @ core::Query::Invariant(_),
        } => Ok((model, query)),
        _ => Err(unsupported(
            "behavior contrast requires a declared invariant",
        )),
    }
}

fn fixed(selected: &Selection) -> Vec<core::Value> {
    selected
        .constants
        .iter()
        .map(|(_, value)| value.clone().expect("fixed scenario"))
        .collect()
}

pub(super) fn assess(
    elaboration: &Elaboration<'_>,
    property: &str,
    baseline: &ReplayReport,
    alternative: &str,
    meter: &core::Meter,
    result: &mut BehaviorAssessment,
) -> Result<(), Diagnostic> {
    let a = elaboration.select(&baseline.selection.scenario, property, Default::default())?;
    let b = elaboration.select(alternative, property, Default::default())?;
    let (model_a, property_a) = invariant(&a)?;
    let (model_b, property_b) = invariant(&b)?;
    let pin_a = fixed(&a);
    let observer = model_a
        .pinned_invariant(property_a, &pin_a, meter)
        .map_err(|error| stage_error(error, meter))?;
    let witness = &baseline.witness;
    let initial = decode(&a.atoms, &a.variables, &witness.initial, meter)?;
    let calls = witness
        .steps
        .iter()
        .map(|step| decode_call(&b, step, meter));
    let report = model_b.try_project_pinned_schedule(
        property_b,
        &fixed(&b),
        &initial,
        calls,
        meter,
        |index, alternative, truth_b| {
            let baseline;
            let source = if index == 0 {
                &initial
            } else {
                baseline = decode(
                    &a.atoms,
                    &a.variables,
                    &witness.steps[index - 1].destination,
                    meter,
                )?;
                &baseline
            };
            let truth_a = observer
                .evaluate(source, meter)
                .map_err(|error| stage_error(error, meter))?;
            if result.first_difference.is_none() {
                result.first_difference = difference(&a, index, source, alternative);
            }
            if result.first_truth_difference.is_none() && truth_a != truth_b {
                result.first_truth_difference = Some(BehaviorTruthDifference {
                    state: index,
                    baseline: truth_a,
                    alternative: truth_b,
                });
            }
            result.final_baseline_truth = Some(truth_a);
            Ok(())
        },
    );
    result.completed_steps = report.completed;
    result.first_false = report.first_false;
    result.final_alternative_truth = report.final_truth;
    result.path = match report.outcome {
        Ok(core::ScheduleOutcome::Completed) => BehaviorPath::Completed,
        Ok(core::ScheduleOutcome::InitialRejected) => BehaviorPath::InitialRejected,
        Ok(core::ScheduleOutcome::Blocked { call }) => {
            let step = &witness.steps[call - 1];
            BehaviorPath::Blocked(BehaviorBlockedCall {
                call,
                source_state: call - 1,
                action: step.action.clone(),
                arguments: step.arguments.clone(),
            })
        }
        Err(core::ScheduleFailure::Decode(error) | core::ScheduleFailure::Observation(error)) => {
            return Err(error);
        }
        Err(core::ScheduleFailure::Validation(error)) => return Err(stage_error(error, meter)),
        Err(core::ScheduleFailure::InvalidCall { call }) => {
            return Err(super::inconsistent(&format!("invalid call {call}")));
        }
        Err(core::ScheduleFailure::UnsupportedRelation { call }) => {
            return Err(unsupported(format!("unsupported_relation at call {call}")));
        }
    };
    Ok(())
}

fn stage_error(error: core::ReplayError, meter: &core::Meter) -> Diagnostic {
    if error == core::ReplayError::NoInstance {
        no_instance()
    } else {
        replay_error(error, meter.work())
    }
}

fn unsupported(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Unsupported, message)
}

fn difference(
    selected: &Selection,
    state: usize,
    a: &core::State,
    b: &core::State,
) -> Option<BehaviorDifference> {
    let mut changes = Vec::new();
    let mut omitted_names = Vec::new();
    let mut total_changed = 0;
    let mut remaining = CHANGE_BYTE_LIMIT - 128;
    for ((a, b), name) in a.iter().zip(b).zip(&selected.variables) {
        if a == b {
            continue;
        }
        total_changed += 1;
        if changes.len() + omitted_names.len() == MAX_SHOWN_CHANGES {
            continue;
        }
        let mut allowance = remaining;
        if reserve(&mut allowance, 64 + 6 * name.len()).is_some()
            && bound_value(&selected.atoms, a, &mut allowance).is_some()
            && bound_value(&selected.atoms, b, &mut allowance).is_some()
        {
            let change = BehaviorValueDifference {
                name: name.clone(),
                baseline: named(&selected.atoms, a.clone()),
                alternative: named(&selected.atoms, b.clone()),
            };
            remaining -= serde_json::to_vec(&change)
                .expect("serializable values")
                .len()
                + 1;
            changes.push(change);
        } else if name.len() < remaining {
            let length = serde_json::to_vec(name)
                .expect("serializable variable name")
                .len();
            if reserve(&mut remaining, length + 1).is_some() {
                omitted_names.push(name.clone());
            }
        }
    }
    (total_changed != 0).then(|| BehaviorDifference {
        state,
        total_changed,
        omitted: total_changed - changes.len(),
        changes,
        omitted_names,
    })
}

// Bound temporary name expansion before allocating named values. Charge the
// exact encoded pair size for successful samples.
fn bound_value(scope: &crate::Scope, value: &core::Value, remaining: &mut usize) -> Option<()> {
    use core::ValueRef::*;
    reserve(remaining, 48)?;
    match value.kind() {
        Bool(_) | Nat(_) => {}
        Atom(sort, index) => {
            reserve(
                remaining,
                24 + 6 * (sort.len() + scope[sort.as_ref()][index].len()),
            )?;
        }
        Record(fields) | Seq(fields) => {
            for item in fields {
                bound_value(scope, item, remaining)?;
            }
        }
        Set(items) => {
            for item in items.iter() {
                bound_value(scope, item, remaining)?;
            }
        }
        Map(entries) => {
            for (key, value) in entries.iter() {
                reserve(remaining, 4)?;
                bound_value(scope, key, remaining)?;
                bound_value(scope, value, remaining)?;
            }
        }
    }
    Some(())
}

fn reserve(remaining: &mut usize, bytes: usize) -> Option<()> {
    *remaining = remaining.checked_sub(bytes)?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_differences_survive_both_display_caps() {
        let mut source = String::from("model Caps {");
        for index in 0..17 {
            source.push_str(&format!(" var v{index}: Bool"));
        }
        source.push_str(" init { true } invariant Safe = true scenario A {} check Safe in A }");
        let document = crate::prepare(&source).unwrap();
        let selected = Elaboration::read(document.tree.root())
            .unwrap()
            .select("A", "Safe", Default::default())
            .unwrap();
        let a = vec![core::Value::Bool(false); 17];
        let mut b = vec![core::Value::Bool(true); 17];
        let capped = difference(&selected, 1, &a, &b).unwrap();
        assert_eq!(
            (capped.total_changed, capped.changes.len(), capped.omitted),
            (17, 16, 1)
        );
        b[0] = core::Value::Seq(vec![core::Value::Bool(true); 3_000]);
        let capped = difference(&selected, 1, &a, &b).unwrap();
        assert_eq!(
            (capped.total_changed, capped.changes.len(), capped.omitted),
            (17, 15, 2)
        );
        assert_eq!(capped.omitted_names, [selected.variables[0].clone()]);

        let mut one_large_change = a.clone();
        one_large_change[0] = b[0].clone();
        let capped = difference(&selected, 1, &a, &one_large_change).unwrap();
        assert_eq!(
            (capped.total_changed, capped.changes.len(), capped.omitted),
            (1, 0, 1)
        );
        assert_eq!(capped.omitted_names, [selected.variables[0].clone()]);
    }
}
