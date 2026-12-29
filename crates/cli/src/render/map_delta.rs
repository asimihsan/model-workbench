//! Entry-level changes for the text rendering of a strictly replayed trace.
use std::{
    cmp::Ordering,
    fmt::{self, Write},
};

use model_workbench::Value;

/// Replayed maps use unique, canonically ordered typed keys. Recurse only when
/// both entries are maps, preserving the distinction between empty and absent.
fn visit<'a>(
    before: Option<&'a Value>,
    after: Option<&'a Value>,
    keys: &mut Vec<&'a Value>,
    emit: &mut impl FnMut(&[&'a Value], Option<&'a Value>) -> fmt::Result,
) -> fmt::Result {
    if before == after {
        return Ok(());
    }
    let (Some(Value::Map(before)), Some(Value::Map(after))) = (before, after) else {
        return emit(keys, after);
    };
    let mut before = before.iter().peekable();
    let mut after = after.iter().peekable();
    loop {
        let order = match (before.peek(), after.peek()) {
            (Some((old, _)), Some((new, _))) => old.cmp(new),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => break,
        };
        let (key, old, new) = match order {
            Ordering::Less => {
                let (key, old) = before.next().expect("old key");
                (key, Some(old), None)
            }
            Ordering::Greater => {
                let (key, new) = after.next().expect("new key");
                (key, None, Some(new))
            }
            Ordering::Equal => {
                let (key, old) = before.next().expect("equal old key");
                let (_, new) = after.next().expect("equal new key");
                (key, Some(old), Some(new))
            }
        };
        keys.push(key);
        let rendered = visit(old, new, keys, emit);
        keys.pop();
        rendered?;
    }
    Ok(())
}

// A trace stores each complete value once. A delta can repeat a large
// ancestor key for every changed leaf, so bound that text expansion.
const DELTA_FIELD_BYTES: usize = 4_096;

struct FieldDelta(String);

impl Write for FieldDelta {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.len() > DELTA_FIELD_BYTES - self.0.len() {
            return Err(fmt::Error);
        }
        self.0.push_str(text);
        Ok(())
    }
}

pub(super) fn changes<'a>(
    fields: impl Iterator<Item = (&'a str, Option<&'a Value>, &'a Value)>,
) -> String {
    let mut output = String::new();
    let mut keys = Vec::new();
    for (name, before, after) in fields {
        let mut field = FieldDelta(String::new());
        let rendered = visit(before, Some(after), &mut keys, &mut |path, value| {
            if !field.0.is_empty() {
                field.write_str(", ")?;
            }
            if value.is_none() {
                field.write_str("remove ")?;
            }
            field.write_str(name)?;
            for key in path {
                write!(field, "[{key}]")?;
            }
            if let Some(value) = value {
                write!(field, "={value}")?;
            }
            Ok(())
        });
        if rendered.is_ok() && field.0.is_empty() {
            continue;
        }
        if !output.is_empty() {
            output.push_str(", ");
        }
        if rendered.is_ok() {
            output.push_str(&field.0);
        } else {
            write!(output, "{name}={after}").expect("write to string");
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeMap;

    fn flags(entries: BTreeMap<u32, bool>) -> Value {
        Value::Map(
            entries
                .into_iter()
                .map(|(k, v)| (Value::Nat(k), Value::Bool(v)))
                .collect(),
        )
    }

    fn nested(entries: BTreeMap<u32, BTreeMap<u32, bool>>) -> Value {
        Value::Map(
            entries
                .into_iter()
                .map(|(k, v)| (Value::Nat(k), flags(v)))
                .collect(),
        )
    }

    // Apply typed edits through a separate ordered map representation.
    fn apply(current: &mut Option<Value>, path: &[&Value], next: Option<&Value>) {
        if let [key, rest @ ..] = path {
            let Some(Value::Map(items)) = current.as_mut() else {
                panic!("missing parent map")
            };
            let mut map: BTreeMap<_, _> = std::mem::take(items).into_iter().collect();
            let mut child = map.remove(*key);
            apply(&mut child, rest, next);
            if let Some(value) = child {
                map.insert((*key).clone(), value);
            }
            *items = map.into_iter().collect();
        } else {
            *current = next.cloned();
        }
    }

    fn maps() -> impl Strategy<Value = Option<Value>> {
        proptest::option::of(
            proptest::collection::btree_map(
                0u32..5,
                proptest::collection::btree_map(0u32..5, any::<bool>(), 0..5),
                0..5,
            )
            .prop_map(nested),
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn stable_edits_reconstruct_optional_nested_maps(before in maps(), after in maps()){
            let mut result=before.clone();
            let mut seen=Vec::new();
            visit(before.as_ref(),after.as_ref(),&mut Vec::new(),&mut |path,next|{
                seen.push(path.iter().map(|key|(*key).clone()).collect::<Vec<_>>());
                apply(&mut result,path,next);
                Ok(())
            }).unwrap();
            prop_assert_eq!(&result,&after);
            prop_assert!(seen.windows(2).all(|pair|pair[0]<pair[1]));
            prop_assert_eq!(seen.is_empty(),before==after);
        }
    }

    #[test]
    fn repeated_long_keys_fall_back_to_one_complete_binding() {
        let key = Value::Atom(model_workbench::Atom {
            sort: "Host".into(),
            name: "h".repeat(2048),
        });
        let model_value = |value| {
            Value::Map(vec![(
                key.clone(),
                flags(BTreeMap::from([(0, value), (1, value)])),
            )])
        };
        let before = model_value(false);
        let after = model_value(true);
        assert_eq!(
            changes([("cached", Some(&before), &after)].into_iter()),
            format!("cached={after}")
        );
    }

    #[test]
    fn empty_maps_and_removed_entries_render_differently() {
        let before = nested(BTreeMap::from([
            (0, BTreeMap::from([(0, true)])),
            (1, BTreeMap::new()),
        ]));
        let after = nested(BTreeMap::from([(0, BTreeMap::new()), (2, BTreeMap::new())]));
        assert_eq!(
            changes([("messages", Some(&before), &after)].into_iter()),
            "remove messages[0][0], remove messages[1], messages[2]={}"
        );
        assert_eq!(
            changes([("messages", None, &Value::Map(vec![]))].into_iter()),
            "messages={}"
        );
    }
}
