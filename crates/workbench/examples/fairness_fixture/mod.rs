//! Shared source and expected fairness settings for the test and profile.

#[path = "print_shop.rs"]
mod shop;

pub const FAIR_LOCK: &str = include_str!("../../../../examples/fair-lock/fair_lock.model");
pub use shop::PRINT_PROPERTY;

pub fn print_shop() -> (String, Vec<(String, bool)>) {
    shop::generate(true)
}
