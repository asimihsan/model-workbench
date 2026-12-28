pub(crate) use model_workbench_protocol::strict_json::{Strict, binding_shapes};
use std::collections::BTreeSet;

pub(crate) fn unique<'a>(items: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen = BTreeSet::new();
    items.into_iter().all(|item| seen.insert(item))
}
