mod step;

use std::cell::Cell;

use crate::Diagnostic;
#[cfg(feature = "branch-observation-study")]
use crate::{ActionActivity, State};

/// Counts work shared across phases of one finite check or replay.
pub struct Meter {
    #[cfg(not(feature = "shared-safety-study"))]
    limit: Option<u64>,
    #[cfg(feature = "shared-safety-study")]
    limit: Cell<Option<u64>>,
    work: Cell<u64>,
    #[cfg(feature = "branch-observation-study")]
    branches: Cell<u64>,
    #[cfg(feature = "branch-observation-study")]
    additional_branches: Vec<Cell<u64>>,
    #[cfg(all(
        feature = "branch-observation-study",
        feature = "behavioral-reduction-study"
    ))]
    branch_sites_configured: bool,
    #[cfg(feature = "branch-observation-study")]
    action_activity: Vec<Cell<ActionActivity>>,
}

impl Meter {
    pub fn new(limit: Option<u64>) -> Self {
        Self {
            #[cfg(not(feature = "shared-safety-study"))]
            limit,
            #[cfg(feature = "shared-safety-study")]
            limit: Cell::new(limit),
            work: Cell::new(0),
            #[cfg(feature = "branch-observation-study")]
            branches: Cell::new(0),
            #[cfg(feature = "branch-observation-study")]
            additional_branches: Vec::new(),
            #[cfg(all(
                feature = "branch-observation-study",
                feature = "behavioral-reduction-study"
            ))]
            branch_sites_configured: false,
            #[cfg(feature = "branch-observation-study")]
            action_activity: Vec::new(),
        }
    }

    pub(crate) fn limit(&self) -> Option<u64> {
        #[cfg(not(feature = "shared-safety-study"))]
        {
            self.limit
        }
        #[cfg(feature = "shared-safety-study")]
        {
            self.limit.get()
        }
    }

    #[cfg(feature = "shared-safety-study")]
    pub(crate) fn remaining(&self) -> u64 {
        self.limit().expect("finite search meter") - self.work()
    }

    pub(crate) fn remaining_capped(&self, cap: usize) -> usize {
        self.limit().map_or(cap, |limit| {
            usize::try_from(limit - self.work())
                .unwrap_or(usize::MAX)
                .min(cap)
        })
    }

    #[cfg(feature = "shared-safety-study")]
    pub(crate) fn bound_remaining(&self, remaining: u64) {
        self.limit.set(Some(self.work().saturating_add(remaining)));
    }

    pub fn work(&self) -> u64 {
        self.work.get()
    }

    #[cfg(feature = "branch-observation-study")]
    pub fn with_branch_sites(mut self, count: usize) -> Self {
        #[cfg(feature = "behavioral-reduction-study")]
        {
            self.branch_sites_configured = count > 0;
        }
        self.additional_branches
            .resize_with(count.saturating_sub(1), Cell::default);
        self
    }

    #[cfg(feature = "branch-observation-study")]
    fn branch_bits(&self, site: usize) -> Option<&Cell<u64>> {
        if site == 0 {
            Some(&self.branches)
        } else {
            self.additional_branches.get(site - 1)
        }
    }

    #[cfg(feature = "branch-observation-study")]
    pub(crate) fn enter_branch(&self, site: usize, arm: u8) {
        if let (Some(bits), Some(bit)) = (self.branch_bits(site), 1u64.checked_shl(arm.into())) {
            bits.set(bits.get() | bit);
        }
    }

    #[cfg(feature = "branch-observation-study")]
    pub fn observed_branches(&self, site: usize) -> u64 {
        self.branch_bits(site).map_or(0, Cell::get)
    }

    /// Observe named edges that a check visits with this meter. The slots match
    /// the selected model's action declaration order. Cached edges that a check
    /// does not traverse are outside the observation.
    #[cfg(feature = "branch-observation-study")]
    pub fn with_action_activity(mut self, actions: usize) -> Self {
        self.action_activity.resize_with(actions, Cell::default);
        self
    }

    #[cfg(feature = "branch-observation-study")]
    pub(crate) fn observe_action(&self, action: usize, source: &State, target: &State) {
        if let Some(slot) = self.action_activity.get(action) {
            let mut count = slot.get();
            count.named = count.named.saturating_add(1);
            if source != target {
                count.changing = count.changing.saturating_add(1);
            }
            slot.set(count);
        }
    }

    #[cfg(feature = "branch-observation-study")]
    pub fn action_activity(&self) -> impl ExactSizeIterator<Item = ActionActivity> + '_ {
        self.action_activity.iter().map(Cell::get)
    }

    #[cfg(all(
        feature = "branch-observation-study",
        feature = "behavioral-reduction-study"
    ))]
    pub(crate) fn observes_search(&self) -> bool {
        self.branch_sites_configured || !self.action_activity.is_empty()
    }

    /// Pay an entire recorded cost or leave the meter untouched.
    pub(crate) fn try_charge(&self, cost: u64) -> bool {
        let Some(next) = self.work().checked_add(cost) else {
            return false;
        };
        if self.limit().is_some_and(|limit| next > limit) {
            return false;
        }
        self.work.set(next);
        true
    }

    /// Charge a prefix of recorded unit operations. A failed charge retains the
    /// affordable units, as repeated calls to `charge` would.
    #[cfg(any(
        feature = "shared-safety-study",
        feature = "behavioral-reduction-study"
    ))]
    pub(crate) fn charge_unit_prefix(&self, cost: u64) -> bool {
        let work = self.work();
        if let Some(limit) = self.limit()
            && cost > limit.saturating_sub(work)
        {
            self.work.set(limit);
            return false;
        }
        self.work.set(work.saturating_add(cost));
        true
    }

    pub fn charge(&self) -> Result<(), Diagnostic> {
        let (admitted, next_work) = step::charge_step!(self.work(), self.limit());
        if admitted {
            self.work.set(next_work);
            Ok(())
        } else {
            Err(Diagnostic::WorkLimit)
        }
    }
}

/// Bound recursive type checks over shared expression bodies before evaluation.
pub(crate) struct StaticTypeBudget {
    #[cfg(feature = "behavioral-reduction-study")]
    pub(crate) partial_queue_op: Cell<bool>,
    work: Meter,
    depth: Cell<usize>,
    #[cfg(all(
        feature = "branch-observation-study",
        feature = "behavioral-reduction-study"
    ))]
    observation_markers: Cell<bool>,
    #[cfg(all(
        feature = "branch-observation-study",
        feature = "behavioral-reduction-study"
    ))]
    reject_observation_markers: bool,
}

impl StaticTypeBudget {
    const WORK_LIMIT: u64 = 1 << 18;
    const DEPTH_LIMIT: usize = 32;

    pub fn new() -> Self {
        Self {
            work: Meter::new(Some(Self::WORK_LIMIT)),
            #[cfg(feature = "behavioral-reduction-study")]
            partial_queue_op: Cell::new(false),
            depth: Cell::new(0),
            #[cfg(all(
                feature = "branch-observation-study",
                feature = "behavioral-reduction-study"
            ))]
            observation_markers: Cell::new(false),
            #[cfg(all(
                feature = "branch-observation-study",
                feature = "behavioral-reduction-study"
            ))]
            reject_observation_markers: false,
        }
    }

    #[cfg(all(
        feature = "branch-observation-study",
        feature = "behavioral-reduction-study"
    ))]
    pub(crate) fn without_observation_markers(mut self) -> Self {
        self.reject_observation_markers = true;
        self
    }

    #[cfg(all(
        feature = "branch-observation-study",
        feature = "behavioral-reduction-study"
    ))]
    pub(crate) fn note_observation_marker(&self) -> Result<(), Diagnostic> {
        self.observation_markers.set(true);
        if self.reject_observation_markers {
            return Err(Diagnostic::InvalidRead);
        }
        Ok(())
    }

    #[cfg(all(
        feature = "branch-observation-study",
        feature = "behavioral-reduction-study"
    ))]
    pub(crate) fn has_observation_markers(&self) -> bool {
        self.observation_markers.get()
    }

    pub fn enter(&self) -> Result<TypeFrame<'_>, Diagnostic> {
        if self.depth.get() >= Self::DEPTH_LIMIT {
            return Err(Diagnostic::StaticTypingLimit);
        }
        self.work
            .charge()
            .map_err(|_| Diagnostic::StaticTypingLimit)?;
        self.depth.set(self.depth.get() + 1);
        Ok(TypeFrame(&self.depth))
    }

    pub fn account_value(&self, value: &crate::Value) -> Result<(), Diagnostic> {
        value
            .account_nodes(&mut 0, Some(&self.work))
            .map_err(|error| {
                if error == Diagnostic::WorkLimit {
                    Diagnostic::StaticTypingLimit
                } else {
                    error
                }
            })
    }
}

pub(crate) struct TypeFrame<'a>(&'a Cell<usize>);

impl Drop for TypeFrame<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

#[cfg(all(test, feature = "branch-observation-study"))]
#[test]
fn branch_sites_keep_separate_masks_and_ignore_invalid_marks() {
    let meter = Meter::new(Some(0)).with_branch_sites(2);
    meter.enter_branch(0, 0);
    meter.enter_branch(1, 63);
    meter.enter_branch(1, 64);
    meter.enter_branch(2, 4);
    assert_eq!(meter.observed_branches(0), 1);
    assert_eq!(meter.observed_branches(1), 1 << 63);
    assert_eq!(meter.observed_branches(2), 0);
    assert_eq!(meter.work(), 0);
}
