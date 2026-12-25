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
            row.push(match self.values.get(value) {
                Some(number) => number,
                None => self.values.insert(Rc::new(value.clone()))?,
            });
        }
        Ok(Row(row))
    }

    pub fn contains(&self, row: &Row) -> bool {
        self.rows.get(&row.0).is_some()
    }

    /// The state's number, after adding the state if it is new.
    pub fn insert(&mut self, row: Row) -> Result<usize, Diagnostic> {
        self.rows.insert(row.0.into()).map(|number| number as usize)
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

    pub fn cursor(&self) -> Cursor<'_, S> {
        Cursor {
            states: self,
            current: None,
        }
    }
}

/// Reads one state at a time. Moving to another state copies only the values
/// that differ, so it suits a pass over many states.
pub(super) struct Cursor<'a, S = RandomState> {
    states: &'a States<S>,
    current: Option<(usize, State)>,
}

impl<S: BuildHasher + Default> Cursor<'_, S> {
    pub fn move_to(&mut self, index: usize) -> &State {
        let states = self.states;
        let (at, state) = self
            .current
            .get_or_insert_with(|| (index, states.get(index)));
        let held = states.rows.items[*at].iter();
        let wanted = states.rows.items[index].iter();
        for (value, (held, &wanted)) in state.iter_mut().zip(held.zip(wanted)) {
            if *held != wanted {
                *value = Value::clone(&states.values.items[wanted as usize]);
            }
        }
        *at = index;
        state
    }
}

#[cfg(test)]
pub(super) mod tests;
