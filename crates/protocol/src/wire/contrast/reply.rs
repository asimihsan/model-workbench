//! Browser contrast presentation and bounded inline evidence.

use serde::Serialize;

use super::Mode;
use crate::{
    Binding, Instance, Lasso, SelectionInfo, State, WorkUnits,
    check::v2::CheckStatistics,
    contrast::v1::{
        Assessment, Assumptions, BehaviorDifference, BehaviorValueDifference, FairnessChanges,
        Origin, ReportStatus, StageStatus,
    },
    wire::{WireDiagnostic, check::OrdinaryOutcome},
};

pub const CONTRAST_PRESENTATION: bool = true;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ContrastKind {
    Contrast,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ContrastReport<'a> {
    pub kind: ContrastKind,
    pub mode: Mode,
    pub source_sha256: &'a str,
    pub property: &'a str,
    pub status: ReportStatus,
    pub diagnostic: Option<WireDiagnostic>,
    pub work: WorkUnits,
    pub work_limit: WorkUnits,
    pub work_is_lower_bound: bool,
    pub instance: Option<&'a Instance>,
    pub baseline: ContrastSide<'a>,
    pub alternative: ContrastSide<'a>,
    pub binding_changes: &'a [BehaviorValueDifference],
    pub fairness_changes: Option<FairnessChanges<'a>>,
    pub assessment: Assessment<'a>,
    pub selected_state: Option<SelectedState<'a>>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub observables: &'a [String],
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ContrastSide<'a> {
    pub scenario: &'a str,
    pub origin: Origin,
    pub search_status: StageStatus,
    pub result: Option<SearchResult<'a>>,
    pub diagnostic: Option<WireDiagnostic>,
    pub assumptions: Option<Assumptions<'a>>,
    pub replay: Option<ContrastReplay<'a>>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SearchResult<'a> {
    pub outcome: OrdinaryOutcome,
    pub selection: &'a SelectionInfo,
    pub stats: CheckStatistics,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContrastReplay<'a> {
    Verified {
        work: WorkUnits,
        calls: usize,
        lasso: Option<&'a Lasso>,
        trace_omitted: bool,
        trace: Option<&'a str>,
    },
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SelectedState<'a> {
    pub state: usize,
    pub baseline: Option<&'a State>,
    pub incoming_call: Option<IncomingCall<'a>>,
    pub incoming_call_omitted: bool,
    pub baseline_omitted: bool,
    pub alternative_reached: Option<bool>,
    pub difference: Option<&'a BehaviorDifference>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct IncomingCall<'a> {
    pub action: &'a str,
    pub arguments: &'a [Binding],
}
