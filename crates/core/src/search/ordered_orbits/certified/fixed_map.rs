//! Constant total maps are admissible when every generator preserves the
//! key/value pairing. Maps are still excluded from ordered state keys.
use super::super::{OrderedOrbitPlan, words};
use crate::{Diagnostic, MapRef, Meter, Sort};

pub(super) fn certify(
    sort: &Sort,
    key: &Sort,
    item: &Sort,
    map: MapRef<'_>,
    plan: &OrderedOrbitPlan<'_>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    if !matches!(key, Sort::Bool | Sort::Atom { .. }) {
        return Err(Diagnostic::InvalidRead);
    }
    words(item, meter, 0)?;
    sort.maximum_value_nodes().ok_or(Diagnostic::StateLimit)?;
    for swap in plan.generators() {
        meter.charge()?;
        for (key, item) in map.iter() {
            let renamed_key = swap.value(key, meter)?;
            let renamed_item = swap.value(item, meter)?;
            let paired = map.get(&renamed_key).ok_or(Diagnostic::InvalidLiteral)?;
            // Charge the retained entry before comparing its complete value.
            paired.account_nodes(&mut 0, Some(meter))?;
            if paired != &renamed_item {
                return Err(Diagnostic::InvalidRead);
            }
        }
    }
    Ok(())
}
