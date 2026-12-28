//! Small, bounded observers for explicitly mapped implementation events.

use super::HistoryUpdate;

/// A caller-assigned request identity. Keep the mapping stable for the
/// entire observation, including across application restarts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestSlot(u8);

impl RequestSlot {
    pub fn new(index: u8) -> Option<Self> {
        (index < u64::BITS as u8).then_some(Self(index))
    }

    fn mask(self) -> u64 {
        1 << self.0
    }
}

/// Detect a second observed application effect for the same request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtMostOnce(u64);

impl AtMostOnce {
    pub fn applied(self, request: RequestSlot) -> HistoryUpdate<Self> {
        let mask = request.mask();
        HistoryUpdate {
            history: Self(self.0 | mask),
            alarm: self.0 & mask != 0,
        }
    }
}

/// Match each reply to a preceding outstanding request. Submissions for
/// an already outstanding identity are treated as retries of that request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResponseOrder(u64);

impl ResponseOrder {
    pub fn requested(self, request: RequestSlot) -> Self {
        Self(self.0 | request.mask())
    }

    pub fn replied(self, request: RequestSlot) -> HistoryUpdate<Self> {
        let mask = request.mask();
        HistoryUpdate {
            history: Self(self.0 & !mask),
            alarm: self.0 & mask == 0,
        }
    }
}

/// Check acknowledgements accepted by one endpoint against its observed
/// generation. Adapters track separate instances for independent endpoints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AcknowledgementGeneration(Option<u64>);

impl AcknowledgementGeneration {
    pub fn opened(generation: u64) -> Self {
        Self(Some(generation))
    }

    pub fn accepted(self, generation: u64) -> HistoryUpdate<Self> {
        HistoryUpdate {
            history: self,
            alarm: self.0 != Some(generation),
        }
    }
}

/// Detect accepted tokens below the highest token previously accepted by
/// one resource. Retain the observer when the application restarts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FencingOrder(Option<u64>);

impl FencingOrder {
    pub fn accepted(self, token: u64) -> HistoryUpdate<Self> {
        HistoryUpdate {
            history: Self(self.0.max(Some(token))),
            alarm: self.0.is_some_and(|highest| token < highest),
        }
    }
}
