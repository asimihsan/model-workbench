use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Value {
    Bool(bool),
    Atom(Atom),
    Record(Vec<Value>),
    Set(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Seq(Vec<Value>),
    Nat(u32),
}

/// The notation the CLI prints: sets and maps in braces, records in parentheses,
/// sequences in brackets, atoms by name.
impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn collection(
            f: &mut std::fmt::Formatter<'_>,
            open: &str,
            close: &str,
            values: &[Value],
        ) -> std::fmt::Result {
            f.write_str(open)?;
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{value}")?;
            }
            f.write_str(close)
        }
        match self {
            Value::Bool(value) => write!(f, "{value}"),
            Value::Nat(value) => write!(f, "{value}"),
            Value::Atom(atom) => f.write_str(&atom.name),
            Value::Record(fields) => collection(f, "(", ")", fields),
            Value::Set(items) => collection(f, "{", "}", items),
            Value::Seq(items) => collection(f, "[", "]", items),
            Value::Map(entries) => {
                f.write_str("{")?;
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{key}: {value}")?;
                }
                f.write_str("}")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Atom {
    pub sort: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub name: String,
    pub value: Value,
}

pub type State = Vec<Binding>;
pub type Scope = BTreeMap<String, Vec<String>>;

/// Reserved action label for an implicit or explicitly recorded stutter.
pub const STUTTER_ACTION: &str = "@stutter";

/// A complete constant assignment in a resolved scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub scope: Scope,
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub action: String,
    pub arguments: Vec<Binding>,
    pub destination: State,
}

impl Step {
    /// Bindings whose values changed from the preceding state.
    pub fn changes<'a>(&'a self, previous: &'a [Binding]) -> impl Iterator<Item = &'a Binding> {
        self.destination
            .iter()
            .filter(|binding| !previous.contains(binding))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Witness {
    pub initial: State,
    pub steps: Vec<Step>,
}

/// Look up a declared state field. An empty collection is still a present value.
pub fn state_field<'a>(state: &'a [Binding], name: &str) -> Option<&'a Value> {
    unique(
        state
            .iter()
            .filter(|binding| binding.name == name)
            .map(|binding| &binding.value),
    )
}

impl Binding {
    /// Ground an argument or state field with a typed value.
    pub fn new(name: impl Into<String>, value: Value) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }
}

impl Value {
    /// Construct a nominal value. The session checks its sort and identity on use.
    pub fn atom(sort: impl Into<String>, name: impl Into<String>) -> Self {
        Self::Atom(Atom {
            sort: sort.into(),
            name: name.into(),
        })
    }

    /// Borrow an entry of a total map by its complete typed key.
    pub fn map_entry(&self, key: &Value) -> Option<&Value> {
        let Self::Map(entries) = self else {
            return None;
        };
        unique(
            entries
                .iter()
                .filter(|(candidate, _)| candidate == key)
                .map(|(_, value)| value),
        )
    }
}

fn unique<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

/// A named update with values in declaration parameter order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct GroundedAction {
    pub name: String,
    pub arguments: Vec<Binding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct SelectionInfo {
    pub model: String,
    pub scenario: String,
    pub property: String,
    pub scope: Scope,
    pub bindings: Vec<Binding>,
}

/// Indices in the witness state sequence, starting at its initial state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Lasso {
    pub grounding: Vec<Binding>,
    pub trigger: u32,
    pub loop_start: u32,
}
