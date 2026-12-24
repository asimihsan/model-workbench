//! Per-traversal fact results indexed by the ordinals a fact can read.

use std::collections::BTreeMap;

use super::admission;
use crate::Diagnostic;
use crate::budget::Meter;

const MAX_ENTRIES: usize = 4_096;
const MAX_CELLS: usize = 16_384;

struct FactSlot<'a> {
    axes: &'a [usize],
    results: BTreeMap<Box<[usize]>, bool>,
}

pub(super) struct FactMemo<'a> {
    slots: Vec<Option<FactSlot<'a>>>,
    key: Vec<usize>,
    entries: usize,
    cells: usize,
    accepting: bool,
}

impl<'a> FactMemo<'a> {
    pub(super) fn new(projections: &'a [Vec<usize>], axis_count: usize) -> Option<Self> {
        let cacheable = |width| width < axis_count && width <= MAX_CELLS;
        if !projections.iter().any(|axes| cacheable(axes.len())) {
            return None;
        }
        let slots = projections
            .iter()
            .map(|axes| {
                cacheable(axes.len()).then(|| FactSlot {
                    axes,
                    results: BTreeMap::new(),
                })
            })
            .collect();
        Some(Self {
            slots,
            key: Vec::new(),
            entries: 0,
            cells: 0,
            accepting: true,
        })
    }

    pub(super) fn evaluate(
        &mut self,
        fact: usize,
        ordinals: &[usize],
        meter: &Meter,
        evaluate: impl FnOnce() -> Result<bool, Diagnostic>,
    ) -> Result<bool, Diagnostic> {
        let Some(slot) = &mut self.slots[fact] else {
            return evaluate();
        };
        meter.charge()?;
        self.key.clear();
        for &axis in slot.axes {
            meter.charge()?;
            self.key.push(ordinals[axis]);
        }
        if let Some(&result) = slot.results.get(self.key.as_slice()) {
            return Ok(result);
        }
        let result = evaluate()?;
        self.accepting = admission::can_insert!(
            self.accepting,
            self.entries,
            self.cells,
            self.key.len(),
            MAX_ENTRIES,
            MAX_CELLS
        );
        if self.accepting {
            slot.results.insert(self.key.as_slice().into(), result);
            self.entries += 1;
            self.cells += self.key.len();
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memo_freezes_on_entry_or_cell_limit_and_preserves_hits() {
        for (width, expected_entries) in [(1, MAX_ENTRIES), (5, MAX_CELLS / 5)] {
            let projections = [(0..width).collect(), (0..width).collect()];
            let mut memo = FactMemo::new(&projections, width + 1).unwrap();
            let meter = Meter::new(None);
            let mut ordinals = vec![0; width + 1];
            for i in 0..=expected_entries {
                ordinals[0] = i;
                assert!(
                    !memo
                        .evaluate(i % 2, &ordinals, &meter, || Ok(false))
                        .unwrap()
                );
            }
            assert!(!memo.accepting);
            assert_eq!(memo.entries, expected_entries);
            assert_eq!(memo.cells, expected_entries * width);
            assert_eq!(
                memo.evaluate(expected_entries % 2, &ordinals, &meter, || Err(
                    Diagnostic::EmptyHead
                )),
                Err(Diagnostic::EmptyHead)
            );
            ordinals[0] = 0;
            ordinals[width] = 1;
            assert!(
                !memo
                    .evaluate(0, &ordinals, &meter, || panic!("cached false"))
                    .unwrap()
            );
        }
    }

    #[test]
    fn uncacheable_wide_keys_leave_the_shared_memo_available() {
        let projections = [(0..=MAX_CELLS).collect(), vec![0]];
        let axis_count = MAX_CELLS + 2;
        let mut memo = FactMemo::new(&projections, axis_count).unwrap();
        let ordinals = vec![0; axis_count];
        let meter = Meter::new(Some(0));
        assert!(!memo.evaluate(0, &ordinals, &meter, || Ok(false)).unwrap());
        assert_eq!(meter.work(), 0);
        assert!(memo.accepting);

        let meter = Meter::new(None);
        assert!(memo.evaluate(1, &ordinals, &meter, || Ok(true)).unwrap());
        assert!(
            memo.evaluate(1, &ordinals, &meter, || panic!("cached"))
                .unwrap()
        );
        assert_eq!(memo.entries, 1);
        assert_eq!(memo.cells, 1);
    }

    #[test]
    fn a_hit_still_obeys_budget_and_a_failed_evaluation_leaves_no_entry() {
        let projections = [vec![0]];
        let mut memo = FactMemo::new(&projections, 2).unwrap();
        assert_eq!(
            memo.evaluate(0, &[0, 0], &Meter::new(None), || Err(Diagnostic::EmptyHead)),
            Err(Diagnostic::EmptyHead)
        );
        assert!(
            memo.evaluate(0, &[0, 0], &Meter::new(None), || Ok(true))
                .unwrap()
        );
        assert_eq!(
            memo.evaluate(0, &[0, 1], &Meter::new(Some(1)), || panic!("no evaluation")),
            Err(Diagnostic::WorkLimit)
        );
        assert!(
            memo.evaluate(0, &[0, 1], &Meter::new(Some(2)), || panic!("cached true"))
                .unwrap()
        );
    }
}
