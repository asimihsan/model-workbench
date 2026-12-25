//! Shared source and expected fairness settings for the test and profile.

use std::fmt::Write as _;

pub const FAIR_LOCK: &str = include_str!("../../../../examples/fair-lock/fair_lock.model");
const PRINT_SHOP: &str = include_str!("../../../../examples/print-shop/print_shop.model");
pub const PRINT_PROPERTY: &str = "AllOrdersPrinted";

const WARMUP: u8 = 1;
const POSTER: u8 = 2;
const MAP: u8 = 4;
const INSPECT: u8 = 8;

fn append_scenario(source: &mut String, name: &str, mask: u8, grouped: bool) {
    writeln!(
        source,
        "scenario {name} extends BellsOnly {{
           bind readInOrder = true
           bind inspectLedger = true"
    )
    .unwrap();
    if mask & WARMUP != 0 {
        source.push_str("assume weak_fair(finishWarmup())\n");
    }
    if grouped {
        if mask & (POSTER | MAP) != 0 {
            assert_eq!(mask & (POSTER | MAP), POSTER | MAP);
            source.push_str("assume all j in Job: weak_fair(hearBell(j))\n");
        }
    } else {
        for (bit, job) in [(POSTER, "Poster"), (MAP, "Map")] {
            if mask & bit != 0 {
                writeln!(source, "assume weak_fair(hearBell({job}))").unwrap();
            }
        }
    }
    if mask & INSPECT != 0 {
        source.push_str("assume weak_fair(inspect())\n");
    }
    source.push_str("}\n");
    writeln!(source, "check {PRINT_PROPERTY} in {name}").unwrap();
}

pub fn print_shop() -> (String, Vec<(String, bool)>) {
    let (body, tail) = PRINT_SHOP.rsplit_once('}').unwrap();
    assert!(tail.trim().is_empty());
    let mut source = body.to_owned();
    let mut settings = Vec::new();
    for mask in 0..16 {
        let ground = format!("SensitivityGround{mask}");
        append_scenario(&mut source, &ground, mask, false);
        settings.push((ground, holds(mask)));
        if mask & (POSTER | MAP) == 0 || mask & (POSTER | MAP) == POSTER | MAP {
            let clause = format!("SensitivityClause{mask}");
            append_scenario(&mut source, &clause, mask, true);
            settings.push((clause, holds(mask)));
        }
    }
    assert_eq!(settings.len(), 24);
    source.push('}');
    (source, settings)
}

fn holds(mask: u8) -> bool {
    mask & (WARMUP | INSPECT) == WARMUP | INSPECT
}
