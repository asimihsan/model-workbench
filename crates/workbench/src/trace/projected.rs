//! Bound named trace construction before copying source identifiers.
use model_workbench_core::{Value, ValueRef, Witness};

use super::{
    FINITE_VERSION, Payload, TEMPORAL_VERSION, TRACE_BYTE_LIMIT, encode, temporal::TemporalPayload,
};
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

/// Encode a checked temporal candidate with the same preallocation bounds as a finite path.
pub(crate) fn encode_projected_lasso(
    source_sha256: &str,
    scenario: &str,
    property: &str,
    selected: &Selection,
    lasso: model_workbench_core::Lasso,
) -> Result<Vec<u8>, Diagnostic> {
    let mut size = ExpandedSize::new(selected, TRACE_BYTE_LIMIT)?;
    size.row(&selected.variables, &lasso.initial)?;
    for step in &lasso.steps {
        match step {
            model_workbench_core::TemporalStep::Named(edge) => size.edge(selected, edge)?,
            model_workbench_core::TemporalStep::Stutter(state) => {
                size.charge(crate::STUTTER_ACTION.len())?;
                size.row(&selected.variables, state)?;
            }
        }
    }
    let bindings = report::selection(selected, scenario, property).bindings;
    let (witness, lasso) = report::temporal_witness(selected, &[], lasso)?;
    encode(
        TEMPORAL_VERSION,
        TemporalPayload {
            base: Payload {
                source_sha256,
                model: &selected.model_name,
                scenario,
                property,
                bindings: &bindings,
                witness: &witness,
            },
            lasso: &lasso,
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
        let mut size = Self::new(selected, limit)?;
        size.row(&selected.variables, &witness.initial)?;
        for edge in &witness.edges {
            size.edge(selected, edge)?;
        }
        Ok(())
    }

    fn new(selected: &'a Selection, limit: usize) -> Result<Self, Diagnostic> {
        let mut size = Self {
            atoms: &selected.atoms,
            remaining: limit,
        };
        for (name, value) in &selected.constants {
            if let Some(value) = value {
                size.binding(name, value)?;
            }
        }
        Ok(size)
    }

    fn edge(
        &mut self,
        selected: &Selection,
        edge: &model_workbench_core::Edge,
    ) -> Result<(), Diagnostic> {
        let action = &selected.actions[edge.action];
        self.charge(br#"{"action":"","arguments":[],"destination":[]}"#.len())?;
        self.charge(action.name.len())?;
        self.row(&action.parameters, &edge.bindings)?;
        self.row(&selected.variables, &edge.target)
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

    #[test]
    #[cfg(feature = "behavioral-reduction-study")]
    fn oversized_trace_preserves_the_replayed_violation() {
        use crate::{ProjectionOutcome, ProjectionVerdict, check_reduced_safety};

        // This counter reaches the prohibited value in 255 steps. The
        // repeated action name alone exceeds the trace publication cap.
        let action = "a".repeat(70_000);
        let bits = (0..8)
            .map(|index| format!("bit{index}"))
            .collect::<Vec<_>>();
        let declarations = bits
            .iter()
            .map(|bit| format!("var {bit}: Bool"))
            .collect::<Vec<_>>()
            .join("\n");
        let initial = bits
            .iter()
            .map(|bit| format!("not {bit}"))
            .collect::<Vec<_>>()
            .join(" and ");
        let final_state = bits.join(" and ");
        let mut writes = vec!["bit0 := not bit0".to_owned()];
        for (index, bit) in bits.iter().enumerate().skip(1) {
            let carry = bits[..index].join(" and ");
            writes.push(format!("{bit} := if {carry} then not {bit} else {bit}"));
        }
        let writes = writes.join("\n");
        let source = format!(
            "model Counter {{
                {declarations}
                init {{ {initial} }}
                action {action}() when not ({final_state}) {{ {writes} }}
                invariant BeforeOverflow = not ({final_state})
                scenario Fixed {{}}
                check BeforeOverflow in Fixed
            }}"
        );
        let document = crate::prepare(&source).unwrap();
        let report =
            check_reduced_safety(&document, "Fixed", "BeforeOverflow", &[], 50_000_000, true)
                .unwrap();
        let ProjectionOutcome::Checked(ProjectionVerdict::Violation(witness)) =
            report.projection.outcome
        else {
            panic!("expected a replayed safety violation");
        };
        assert_eq!(witness.edges.len(), 255);
        assert_eq!(report.projection.stats.states, 256);
        assert!(report.projection.replay_work > 0);
        assert_eq!(report.projection.cutoff, None);
        assert_eq!(
            report.trace.unwrap().unwrap_err().kind,
            DiagnosticKind::Cutoff
        );
    }
}
