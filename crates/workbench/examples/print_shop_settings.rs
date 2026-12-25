//! Emit the tutorial model with sixteen fixed-binding fairness scenarios.
#[path = "fairness_fixture/print_shop.rs"]
mod print_shop;

fn main() {
    print!("{}", print_shop::generate(false).0);
}
