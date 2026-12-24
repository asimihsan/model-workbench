use model_workbench_core as core;

use crate::{Atom, Binding, Diagnostic, DiagnosticKind, Scope, Value};

pub(crate) fn decode(
    scope: &Scope,
    names: &[String],
    bindings: &[Binding],
    meter: &core::Meter,
) -> Result<Vec<core::Value>, Diagnostic> {
    charge_decode(meter)?;
    if names.len() != bindings.len()
        || names
            .iter()
            .zip(bindings)
            .any(|(name, binding)| name != &binding.name)
    {
        return Err(bad_binding(
            "unexpected, missing, or out-of-order binding name",
        ));
    }
    bindings
        .iter()
        .map(|binding| decode_value(scope, &binding.value, &mut 0, 1, meter))
        .collect()
}

fn decode_value(
    scope: &Scope,
    value: &Value,
    nodes: &mut usize,
    depth: usize,
    meter: &core::Meter,
) -> Result<core::Value, Diagnostic> {
    charge_decode(meter)?;
    if depth > 32 {
        return Err(bad_binding("value exceeds the nesting limit"));
    }
    *nodes += 1;
    if *nodes > core::MAX_VALUE_NODES {
        return Err(bad_binding("value exceeds the materialization limit"));
    }
    let mut items = |values: &[Value]| {
        values
            .iter()
            .map(|value| decode_value(scope, value, nodes, depth + 1, meter))
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(match value {
        Value::Bool(value) => core::Value::Bool(*value),
        Value::Atom(atom) => {
            let ordinal = atom_ordinal(scope, atom)
                .ok_or_else(|| bad_binding(format!("unknown atom {}.{}", atom.sort, atom.name)))?;
            core::Value::Atom(atom.sort.as_str().into(), ordinal)
        }
        Value::Record(values) => core::Value::Record(items(values)?),
        Value::Seq(values) => core::Value::Seq(items(values)?),
        Value::Nat(value) => core::Value::Nat(*value as usize),
        Value::Set(values) => core::Value::Set(
            values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    let decoded = decode_value(scope, value, nodes, depth + 1, meter)?;
                    if index > 0 && &values[index - 1] >= value {
                        return Err(bad_binding(
                            "duplicate or out-of-order set or relation entry",
                        ));
                    }
                    Ok(decoded)
                })
                .collect::<Result<_, Diagnostic>>()?,
        ),
        Value::Map(entries) => core::Value::Map(
            entries
                .iter()
                .enumerate()
                .map(|(index, (key, value))| {
                    let decoded_key = decode_value(scope, key, nodes, depth + 1, meter)?;
                    if index > 0 && &entries[index - 1].0 >= key {
                        return Err(bad_binding("duplicate or out-of-order map key"));
                    }
                    Ok((
                        decoded_key,
                        decode_value(scope, value, nodes, depth + 1, meter)?,
                    ))
                })
                .collect::<Result<_, Diagnostic>>()?,
        ),
    })
}

fn atom_ordinal(scope: &Scope, atom: &Atom) -> Option<usize> {
    let names = scope.get(&atom.sort)?;
    if let Some(generated) = atom.name.strip_prefix('@') {
        let ordinal = generated
            .strip_prefix(atom.sort.as_str())?
            .strip_prefix('#')?;
        if ordinal.len() > 10 {
            return None;
        }
        let ordinal = ordinal.parse::<u32>().ok()? as usize;
        return (names.get(ordinal)? == &atom.name).then_some(ordinal);
    }
    names.iter().position(|name| name == &atom.name)
}

pub(crate) fn charge_decode(meter: &core::Meter) -> Result<(), Diagnostic> {
    meter.charge().map_err(|_| {
        Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!("work cutoff after {}", meter.work()),
        )
    })
}

fn bad_binding(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
