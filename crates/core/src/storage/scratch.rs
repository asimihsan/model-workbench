//! Reusable indexed scratch with clearing proportional to touched entries.
#[derive(Debug)]
pub(crate) struct TouchedSlots<T> {
    values: Vec<Option<T>>,
    touched: Vec<usize>,
}

impl<T> TouchedSlots<T> {
    pub fn new(size: usize) -> Self {
        Self {
            values: (0..size).map(|_| None).collect(),
            touched: Vec::new(),
        }
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.values.get(index)?.as_ref()
    }

    /// Returns false for out-of-range or already occupied slots.
    pub fn insert(&mut self, index: usize, value: T) -> bool {
        let Some(slot) = self.values.get_mut(index) else {
            return false;
        };
        if slot.is_some() {
            return false;
        }
        *slot = Some(value);
        self.touched.push(index);
        true
    }

    pub fn clear(&mut self) {
        for index in self.touched.drain(..) {
            self.values[index] = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_drops_only_active_values_and_keeps_first_parent() {
        let mut slots = TouchedSlots::new(100_000);
        assert!(slots.insert(99_999, (7, 3)));
        assert!(!slots.insert(99_999, (9, 5)));
        assert!(!slots.insert(100_000, (0, 0)));
        assert_eq!(slots.get(99_999), Some(&(7, 3)));
        slots.clear();
        assert_eq!(slots.get(99_999), None);
        assert!(slots.insert(99_999, (9, 5)));
        assert_eq!(slots.touched, [99_999]);
    }
}
