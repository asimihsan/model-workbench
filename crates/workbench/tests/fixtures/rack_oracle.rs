//! A six-trit oracle for three primary and three standby placements.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Placement {
    pub primary: [usize; 3],
    pub standby: [usize; 3],
}

pub fn placements() -> impl Iterator<Item = Placement> {
    (0..729usize).map(|ordinal| {
        let digit = |place| ordinal / place % 3;
        Placement {
            primary: [digit(243), digit(81), digit(27)],
            standby: [digit(9), digit(3), digit(1)],
        }
    })
}

impl Placement {
    pub fn admitted(self) -> bool {
        // All three hosts must be used as primaries. Each job then has
        // exactly two choices for the standby on another host.
        (0..3).all(|host| self.primary.contains(&host))
            && self.primary.iter().zip(self.standby).all(|(&p, s)| p != s)
    }

    pub fn survives_rack_a(self) -> bool {
        // Only host two remains after rack A fails.
        (0..3).all(|job| self.primary[job] == 2 || self.standby[job] == 2)
    }
}
