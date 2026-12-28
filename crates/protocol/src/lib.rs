//! Portable types for Model Workbench evidence. A decoded report describes
//! an evidence claim. The model checker establishes whether the claim holds.

pub mod recording;
mod values;
mod work_units;

pub use values::{Atom, Binding, Instance, Scope, State, Step, Value, Witness, state_field};
pub use work_units::WorkUnits;
