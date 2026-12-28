//! Borrow typed state values without serializing them to a wire format.
use crate::{Atom, Binding, Value};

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
