//! Bound named trace construction before copying source identifiers.
use model_workbench_core::{Value, ValueRef, Witness};

use super::{FINITE_VERSION, Payload, TRACE_BYTE_LIMIT, encode};
use crate::{Diagnostic, DiagnosticKind, Scope, elaborate::Selection, report};

pub(crate) fn encode_projected_trace(
    source_sha256: &str,
    scenario: &str,
    property: &str,
    selected: &Selection,
    witness: &Witness,
) -> Result<Vec<u8>, Diagnostic> {
    ExpandedSize::check(selected, witness, TRACE_BYTE_LIMIT)?;
    let bindings = selected
        .constants
        .iter()
        .filter_map(|(name, value)| {
            Some(crate::Binding {
                name: name.clone(),
                value: report::named(&selected.atoms, value.as_ref()?.clone()),
            })
        })
        .collect::<Vec<_>>();
    let witness = report::witness(selected, witness.clone());
    encode(
        FINITE_VERSION,
        Payload {
            source_sha256,
            model: &selected.model_name,
            scenario,
            property,
            bindings: &bindings,
            witness: &witness,
        },
    )
}

/// Lower bound on the emitted JSON length. The bounded encoder also checks
/// escaping, delimiters and the envelope. This pass allocates no wire values.
struct ExpandedSize<'a> {
    atoms: &'a Scope,
    remaining: usize,
}

impl<'a> ExpandedSize<'a> {
    fn check(selected: &'a Selection, witness: &Witness, limit: usize) -> Result<(), Diagnostic> {
        let mut size = Self {
            atoms: &selected.atoms,
            remaining: limit,
        };
        for (name, value) in &selected.constants {
            if let Some(value) = value {
                size.binding(name, value)?;
            }
        }
        size.row(&selected.variables, &witness.initial)?;
        for edge in &witness.edges {
            let action = &selected.actions[edge.action];
            size.charge(br#"{"action":"","arguments":[],"destination":[]}"#.len())?;
            size.charge(action.name.len())?;
            size.row(&action.parameters, &edge.bindings)?;
            size.row(&selected.variables, &edge.target)?;
        }
        Ok(())
    }

    fn charge(&mut self, bytes: usize) -> Result<(), Diagnostic> {
        self.remaining = self.remaining.checked_sub(bytes).ok_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::Cutoff,
                format!("trace exceeds {TRACE_BYTE_LIMIT} bytes"),
            )
        })?;
        Ok(())
    }

    fn row(&mut self, names: &[String], values: &[Value]) -> Result<(), Diagnostic> {
        for (name, value) in names.iter().zip(values) {
            self.binding(name, value)?;
        }
        Ok(())
    }

    fn binding(&mut self, name: &str, value: &Value) -> Result<(), Diagnostic> {
        self.charge(br#"{"name":"","value":}"#.len())?;
        self.charge(name.len())?;
        self.value(value)
    }

    fn value(&mut self, value: &Value) -> Result<(), Diagnostic> {
        // A single-digit natural has the shortest portable value encoding.
        self.charge(br#"{"kind":"nat","value":0}"#.len())?;
        match value.kind() {
            ValueRef::Bool(_) | ValueRef::Nat(_) => {}
            ValueRef::Atom(sort, index) => {
                self.charge(sort.len())?;
                self.charge(self.atoms[sort.as_ref()][index].len())?;
            }
            ValueRef::Record(fields) | ValueRef::Seq(fields) => {
                for field in fields {
                    self.value(field)?;
                }
            }
            ValueRef::Set(items) => {
                for item in items {
                    self.value(item)?;
                }
            }
            ValueRef::Map(entries) => {
                for (key, value) in entries {
                    self.value(key)?;
                    self.value(value)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn repeated_identifiers_are_charged_before_converting_the_witness() {
        let name = "act".repeat(60);
        let source = format!(
            "model Small {{ var bit: Bool init {{ not bit }} action {name}() when true {{ bit := true }} invariant Never = not bit scenario Test {{}} check Never in Test }}"
        );
        let document = crate::prepare(&source).unwrap();
        let selected = crate::elaborate::elaborate_with_storage(
            document.tree.root(),
            "Test",
            "Never",
            crate::StorageMode::Auto,
        )
        .unwrap();
        let edge = model_workbench_core::Edge {
            action: 0,
            name: Arc::from(name),
            bindings: vec![],
            target: vec![Value::Bool(true)],
        };
        let mut witness = Witness {
            initial: vec![Value::Bool(false)],
            edges: vec![edge.clone()],
        };
        assert!(ExpandedSize::check(&selected, &witness, 400).is_ok());
        witness.edges.push(edge);
        assert_eq!(
            ExpandedSize::check(&selected, &witness, 400)
                .unwrap_err()
                .kind,
            DiagnosticKind::Cutoff
        );
    }

    #[test]
    fn nested_atom_names_consume_the_expansion_budget() {
        let atoms = Scope::from([("Tag".into(), vec!["LongAtom".repeat(20)])]);
        let atom = Value::Atom(Arc::from("Tag"), 0);
        let state = Value::Record(vec![Value::Seq(vec![atom.clone(), atom])]);
        let mut size = ExpandedSize {
            atoms: &atoms,
            remaining: 300,
        };
        assert_eq!(size.value(&state).unwrap_err().kind, DiagnosticKind::Cutoff);
    }
}
