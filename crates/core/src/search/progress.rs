//! Observations of completed work in an interrupted labeled invariant search.

use std::collections::VecDeque;

const RECENT_LAYER_LIMIT: usize = 4;

/// Progress at a work cutoff, across admissible static instances.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvariantProgress {
    /// Traversals that finished, including those without initial states.
    pub completed_instances: u64,
    /// Absent when work ran out before an admissible instance started.
    pub active: Option<InvariantInstanceProgress>,
}

/// Breadth-first progress for the one interrupted admissible instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvariantInstanceProgress {
    pub initial_states_complete: bool,
    /// Distinct states admitted after successful evaluation of the invariant.
    pub discovered: u64,
    /// Successfully checked, admitted states. Equal to `discovered` on a work cutoff.
    pub predicate_checked: u64,
    /// States whose entire successor enumeration finished.
    pub fully_expanded: u64,
    /// Known states still waiting to be expanded, excluding the active source.
    pub waiting: u64,
    pub partial_source: Option<ExpansionProgress>,
    /// Up to four most recent nonempty layers that were checked in full.
    /// The last layer gives the deepest fully checked depth.
    pub recent_checked_layers: Vec<CheckedLayer>,
}

/// The source whose successor enumeration was interrupted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExpansionProgress {
    /// Zero-based position in the instance's discovery order.
    pub ordinal: u64,
    pub depth: u64,
}

/// A complete, nonempty layer whose invariant checks finished without a violation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckedLayer {
    pub depth: u64,
    pub states: u64,
}

#[derive(Default)]
pub(super) struct ProgressObserver {
    initial_states_complete: bool,
    fully_expanded: usize,
    expanding: bool,
    current_layer_end: usize,
    recent_layers: VecDeque<CheckedLayer>,
}

impl ProgressObserver {
    pub(super) fn initial_states_finished(&mut self, discovered: usize) {
        self.initial_states_complete = true;
        self.finish_layer(discovered);
    }

    pub(super) fn start_expansion(&mut self) {
        self.expanding = true;
    }

    pub(super) fn finish_expansion(&mut self, discovered: usize) {
        self.expanding = false;
        self.fully_expanded += 1;
        if self.fully_expanded == self.current_layer_end {
            self.finish_layer(discovered);
        }
    }

    fn finish_layer(&mut self, end: usize) {
        let states = end - self.current_layer_end;
        if states == 0 {
            return;
        }
        let depth = self.recent_layers.back().map_or(0, |layer| layer.depth + 1);
        if self.recent_layers.len() == RECENT_LAYER_LIMIT {
            self.recent_layers.pop_front();
        }
        self.recent_layers.push_back(CheckedLayer {
            depth,
            states: states as u64,
        });
        self.current_layer_end = end;
    }

    pub(super) fn snapshot(self, discovered: usize) -> InvariantInstanceProgress {
        let partial_source = self.expanding.then(|| ExpansionProgress {
            ordinal: self.fully_expanded as u64,
            depth: self
                .recent_layers
                .back()
                .expect("source layer was checked")
                .depth,
        });
        InvariantInstanceProgress {
            initial_states_complete: self.initial_states_complete,
            discovered: discovered as u64,
            predicate_checked: discovered as u64,
            fully_expanded: self.fully_expanded as u64,
            waiting: (discovered - self.fully_expanded - usize::from(self.expanding)) as u64,
            partial_source,
            recent_checked_layers: self.recent_layers.into(),
        }
    }
}
