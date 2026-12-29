//! Constant total maps are admissible when every generator preserves the
//! key/value pairing. Maps are still excluded from ordered state keys.
use super::super::{OrderedOrbitPlan, words};
use crate::{Diagnostic, MapRef, Meter, Sort, Value};

pub(super) fn certify(
    sort: &Sort,
    key: &Sort,
    item: &Sort,
    map: MapRef<'_>,
    plan: &OrderedOrbitPlan<'_>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    check_shape(sort, key, item, meter)?;
    for swap in plan.generators() {
        meter.charge()?;
        if !preserved(map, meter, |value| swap.value(value, meter))? {
            return Err(Diagnostic::InvalidRead);
        }
    }
    Ok(())
}

pub(in crate::search::ordered_orbits) fn check_shape(
    sort: &Sort,
    key: &Sort,
    item: &Sort,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    if !matches!(key, Sort::Bool | Sort::Atom { .. }) {
        return Err(Diagnostic::InvalidRead);
    }
    words(item, meter, 0)?;
    sort.maximum_value_nodes().ok_or(Diagnostic::StateLimit)?;
    Ok(())
}

pub(in crate::search::ordered_orbits) fn preserved(
    map: MapRef<'_>,
    meter: &Meter,
    rename: impl Fn(&Value) -> Result<Value, Diagnostic>,
) -> Result<bool, Diagnostic> {
    for (key, item) in map.iter() {
        let renamed_key = rename(key)?;
        let renamed_item = rename(item)?;
        let paired = map.get(&renamed_key).ok_or(Diagnostic::InvalidLiteral)?;
        paired.account_nodes(&mut 0, Some(meter))?;
        if paired != &renamed_item {
            return Ok(false);
        }
    }
    Ok(true)
}
