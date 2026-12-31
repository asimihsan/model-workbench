//! Compare declared inputs, never the particular instance a check found.
use model_workbench_protocol::{SelectionInfo, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Baseline(Option<SelectionInfo>);

impl Baseline {
    // Keep at most the first selection across Worker requests. An unavailable
    // first row must never silently promote a later scenario to baseline.
    pub(crate) fn describe(&mut self, first: bool, row: Option<&serde_json::Value>) -> Vec<String> {
        let mut selection = row.and_then(|value| {
            let mut buffer = vec![0; 65536];
            serde_json::to_writer(buffer.as_mut_slice(), value).ok()?;
            serde::Deserialize::deserialize(value).ok()
        });
        if first {
            self.0 = selection.take();
            if self.0.is_some() {
                return vec!["Baseline for input changes".into()];
            }
        }
        match (&self.0, selection.as_ref()) {
            (Some(before), Some(after)) => changes(before, after),
            _ => vec!["Input comparison unavailable".into()],
        }
    }
}

fn bindings(selection: &SelectionInfo) -> BTreeMap<&str, &Value> {
    selection
        .bindings
        .iter()
        .map(|item| (item.name.as_str(), &item.value))
        .collect()
}

fn changes(before: &SelectionInfo, after: &SelectionInfo) -> Vec<String> {
    let mut lines = Vec::new();
    let mut count = 0;
    let mut add = |label: &str, old: String, new: String| {
        count += 1;
        if count <= 8 {
            let label = if label.len() > 128 {
                "Long input name"
            } else {
                label
            };
            if old == new || old.len() + new.len() > 160 {
                lines.push(format!("{label} changed (values omitted)"));
            } else {
                lines.push(format!("{label} changed from {old} to {new}"));
            }
        }
    };
    let a = &before.scope;
    let b = &after.scope;
    let scope = |items: Option<&Vec<String>>| {
        items
            .map(|v| format!("{{{}}}", v.join(", ")))
            .unwrap_or_else(|| "<absent>".into())
    };
    for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        if a.get(key) != b.get(key) {
            add(
                &format!("Scope {key}"),
                scope(a.get(key)),
                scope(b.get(key)),
            );
        }
    }
    let a = bindings(before);
    let b = bindings(after);
    let binding = |item: Option<&&Value>| {
        item.map(ToString::to_string)
            .unwrap_or_else(|| "<free>".into())
    };
    for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        if a.get(key) != b.get(key) {
            add(key, binding(a.get(key)), binding(b.get(key)));
        }
    }
    if count == 0 {
        lines.push("Same scope and fixed bindings as the baseline".into());
    }
    if count > 8 {
        lines.push(format!("{} more input changes", count - 8));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn selection(names: &[&str], bits: usize) -> serde_json::Value {
        let bindings = names
            .iter()
            .enumerate()
            .filter_map(|(i, name)| {
                let digit = bits / 3usize.pow(i as u32) % 3;
                (digit != 0).then(|| json!({"name":name,"value":{"kind":"bool","value":digit==2}}))
            })
            .collect::<Vec<_>>();
        json!({"model":"Queue","property":"Safe","scenario":"S","scope":{},"bindings":bindings})
    }

    #[test]
    fn compare_fixed_and_free_bindings_in_both_directions() {
        let values = ["<free>", "false", "true"];
        for a in 0..9 {
            let mut base = Baseline::default();
            base.describe(true, Some(&selection(&["x", "y"], a)));
            for b in 0..9 {
                let mut row = selection(&["x", "y"], b);
                row["bindings"].as_array_mut().unwrap().reverse();
                let mut expected = Vec::new();
                for (name, left, right) in [("x", a % 3, b % 3), ("y", a / 3, b / 3)] {
                    if left != right {
                        expected.push(format!(
                            "{name} changed from {} to {}",
                            values[left], values[right]
                        ));
                    }
                }
                if expected.is_empty() {
                    expected.push("Same scope and fixed bindings as the baseline".to_owned());
                }
                assert_eq!(base.describe(false, Some(&row)), expected);
            }
        }
    }

    #[test]
    fn a_diagnostic_never_rebases_a_comparison() {
        let mut base = Baseline::default();
        let row = selection(&[], 0);
        let unavailable = ["Input comparison unavailable"];
        assert_eq!(base.describe(true, None), unavailable);
        assert_eq!(base.describe(false, Some(&row)), unavailable);
        assert_eq!(base.describe(false, Some(&row)), unavailable);
        base.describe(true, Some(&row));
        assert_eq!(base.describe(false, None), unavailable);
        let mut added = row.clone();
        added["scope"] = json!({"Queue":["A","B"]});
        assert_eq!(
            base.describe(false, Some(&added)),
            ["Scope Queue changed from <absent> to {A, B}"]
        );
    }

    #[test]
    fn cap_input_and_display_without_claiming_equality() {
        let mut base = Baseline::default();
        let mut row = selection(&[], 0);
        base.describe(true, Some(&row));
        row["scope"] = json!({"Seat":["x".repeat(161)]});
        assert_eq!(
            base.describe(false, Some(&row)),
            ["Scope Seat changed (values omitted)"]
        );
        row["scope"] = json!({"Seat":["x".repeat(65536)]});
        assert_eq!(
            base.describe(false, Some(&row)),
            ["Input comparison unavailable"]
        );
        let row = selection(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"], 59048);
        let lines = base.describe(false, Some(&row));
        assert_eq!(lines.len(), 9);
        assert_eq!(lines[8], "2 more input changes");
    }
}
