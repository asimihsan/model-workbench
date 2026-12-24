//! Distinct graph and fairness indices, constructed only after bounds checks.
macro_rules! index_type {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub(super) struct $name(usize);
        impl $name {
            pub fn checked(index: usize, len: usize) -> Option<Self> {
                (index < len).then_some(Self(index))
            }
            pub fn index(self) -> usize {
                self.0
            }
        }
    };
}
index_type!(StateId);
index_type!(RuleId);
