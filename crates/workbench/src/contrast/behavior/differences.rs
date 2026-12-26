//! Bounded value differences shared by the path and per-variable reports.

use model_workbench_core as core;

use crate::{elaborate::Selection, report::named};

use super::{BehaviorDifference, BehaviorValueDifference};

const MAX_SHOWN_CHANGES: usize = 16;
pub(super) const CHANGE_BYTE_LIMIT: usize = 64 * 1024;

pub(super) fn difference(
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
        if let Some(change) = sample_difference(selected, name, a, b, &mut remaining) {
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

pub(super) fn sample_difference(
    selected: &Selection,
    name: &str,
    baseline: &core::Value,
    alternative: &core::Value,
    remaining: &mut usize,
) -> Option<BehaviorValueDifference> {
    let mut allowance = *remaining;
    reserve(&mut allowance, 64 + 6 * name.len())?;
    bound_value(&selected.atoms, baseline, &mut allowance)?;
    bound_value(&selected.atoms, alternative, &mut allowance)?;
    let difference = BehaviorValueDifference {
        name: name.to_owned(),
        baseline: named(&selected.atoms, baseline.clone()),
        alternative: named(&selected.atoms, alternative.clone()),
    };
    let length = serde_json::to_vec(&difference)
        .expect("serializable values")
        .len();
    reserve(remaining, length + 1)?;
    Some(difference)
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
    use crate::elaborate::Elaboration;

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
