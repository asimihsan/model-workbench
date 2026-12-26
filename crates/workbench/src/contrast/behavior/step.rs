use model_workbench_core as core;
use serde::Serialize;

use super::{BehaviorAssessment, BehaviorDifference, Selection, differences::difference};

#[derive(Debug, Serialize)]
pub(crate) struct SelectedState {
    pub index: usize,
    pub difference: Option<BehaviorDifference>,
}

pub(super) fn observe(
    assessment: &mut BehaviorAssessment,
    requested: Option<usize>,
    selection: &Selection,
    index: usize,
    baseline: &core::State,
    alternative: &core::State,
) {
    if assessment.first_difference.is_none() {
        assessment.first_difference = difference(selection, index, baseline, alternative);
    }
    if requested == Some(index) {
        assessment.selected_state = Some(Box::new(SelectedState {
            index,
            difference: difference(selection, index, baseline, alternative),
        }));
    }
}
