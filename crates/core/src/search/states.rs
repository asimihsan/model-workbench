//! Discovered states, with each distinct variable value stored once.
//!
//! Neighboring states usually differ in a few variables. A state is held as one
//! number per variable, so a value that many states share takes space once.
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasher, Hash, RandomState};
use std::rc::Rc;

use super::State;
use crate::{Diagnostic, Value};

/// Distinct items, numbered from zero in the order they arrive.
///
/// The map compares whole items after a hash match, so different items that
/// share a hash still receive different numbers.
struct Numbered<T: ?Sized, S> {
    numbers: HashMap<Rc<T>, u32, S>,
    items: Vec<Rc<T>>,
    /// The last number to give out. A further distinct item is an error.
    last: u32,
}

fn number(index: usize, last: u32) -> Result<u32, Diagnostic> {
    match u32::try_from(index) {
        Ok(number) if number <= last => Ok(number),
        _ => Err(Diagnostic::StateLimit),
    }
}

impl<T: Eq + Hash + ?Sized, S: BuildHasher + Default> Numbered<T, S> {
    fn new(last: u32) -> Self {
        Self {
            numbers: HashMap::default(),
            items: Vec::new(),
            last,
        }
    }

    fn get(&self, item: &T) -> Option<u32> {
        self.numbers.get(item).copied()
    }

    fn insert(&mut self, item: Rc<T>) -> Result<u32, Diagnostic> {
        match self.numbers.entry(item) {
            Entry::Occupied(entry) => Ok(*entry.get()),
            Entry::Vacant(entry) => {
                let number = number(self.items.len(), self.last)?;
                self.items.push(Rc::clone(entry.key()));
                Ok(*entry.insert(number))
            }
        }
    }
}

/// One state as the number of each variable's value. Two rows made by the same
/// [`States`] are equal exactly when their states are equal.
pub(super) struct Row(Vec<u32>);

/// Every discovered state, numbered in discovery order.
pub(super) struct States<S = RandomState> {
    values: Numbered<Value, S>,
    rows: Numbered<[u32], S>,
}

impl States {
    pub fn new() -> Self {
        Self::numbered_to(u32::MAX)
    }
}

impl<S: BuildHasher + Default> States<S> {
    /// Tests lower the last number to reach the limit.
    pub fn numbered_to(last: u32) -> Self {
        Self {
            values: Numbered::new(last),
            rows: Numbered::new(last),
        }
    }

    pub fn len(&self) -> usize {
        self.rows.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number a state's values, without adding the state.
    pub fn row(&mut self, state: &[Value]) -> Result<Row, Diagnostic> {
        let mut row = Vec::with_capacity(state.len());
        for value in state {
            row.push(self.value_number(value)?);
        }
        Ok(Row(row))
    }

    /// Number only explicitly written slots. The caller supplies the concrete
    /// parent and a complete, ascending list of writes from the update action.
    pub(super) fn row_after_update(
        &mut self,
        parent: usize,
        state: &[Value],
        written: &[usize],
    ) -> Result<Row, Diagnostic> {
        let mut row = self.rows.items[parent].to_vec();
        debug_assert_eq!(row.len(), state.len());
        debug_assert!(written.windows(2).all(|pair| pair[0] < pair[1]));
        for &slot in written {
            row[slot] = self.value_number(&state[slot])?;
        }
        Ok(Row(row))
    }

    fn value_number(&mut self, value: &Value) -> Result<u32, Diagnostic> {
        match self.values.get(value) {
            Some(number) => Ok(number),
            None => self.values.insert(Rc::new(value.clone())),
        }
    }

    #[cfg(feature = "behavioral-reduction-study")]
    pub(super) fn existing_value_number(&self, value: &Value) -> Option<u32> {
        self.values.get(value)
    }

    #[cfg(feature = "behavioral-reduction-study")]
    pub(super) fn existing_value(&self, ordinal: u32) -> Value {
        Value::clone(&self.values.items[ordinal as usize])
    }

    pub fn contains(&self, row: &Row) -> bool {
        self.rows.get(&row.0).is_some()
    }

    /// The state's number, after adding the state if it is new.
    pub fn insert(&mut self, row: Row) -> Result<usize, Diagnostic> {
        self.rows.insert(row.0.into()).map(|number| number as usize)
    }

    /// Look up a state without adding its values or row to the table.
    pub fn index_of(&self, state: &[Value]) -> Option<usize> {
        let row: Vec<_> = state
            .iter()
            .map(|value| self.values.get(value))
            .collect::<Option<_>>()?;
        self.rows
            .get(row.as_slice())
            .map(|ordinal| ordinal as usize)
    }

    /// Rebuild a discovered state.
    pub fn get(&self, index: usize) -> State {
        let row = &self.rows.items[index];
        row.iter()
            .map(|&number| Value::clone(&self.values.items[number as usize]))
            .collect()
    }

    /// Rebuild every state, in discovery order.
    pub fn iter(&self) -> impl Iterator<Item = State> {
        (0..self.len()).map(|index| self.get(index))
    }

    #[cfg(feature = "behavioral-reduction-study")]
    pub(super) fn project_ordinals(&self, index: usize, slots: &[usize]) -> Vec<u32> {
        let row = &self.rows.items[index];
        slots.iter().map(|&slot| row[slot]).collect()
    }

    /// Borrow a packed row for evaluation while the discovered states are immutable.
    pub fn view(&self, index: usize) -> crate::expression::Current<'_, Value> {
        crate::expression::Current::Interned {
            ids: &self.rows.items[index],
            values: &self.values.items,
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
