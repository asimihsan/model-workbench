//! Version 1 single comparison report.

use std::borrow::Cow;

use serde::{Deserialize, Serialize, de};
use serde_json::Value;

use super::{
    Assessment, Assumptions, InputChanges, Stage, StageName, StageStatus,
    assessment as assessment_contract, assumptions, changes,
};
use crate::{
    Instance, Lasso, WorkUnits,
    check::v2::{DiagnosticReport, Engine},
    quality::v3::TriggerCoverage,
    strict_json::Strict,
};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/contrast/v1")]
    ContrastV1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Fairness,
    Behavior,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Search,
    Supplied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    Complete,
    Cutoff,
    Error,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct AdHoc<'a> {
    pub ad_hoc: bool,
    pub baseline_source_sha256: Option<Cow<'a, str>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Request<'a> {
    pub mode: Mode,
    pub property: Cow<'a, str>,
    pub baseline: Cow<'a, str>,
    pub alternative: Cow<'a, str>,
    pub instance: Option<Cow<'a, Instance>>,
    pub instance_requested: bool,
    pub baseline_origin: Origin,
    pub work_limit: WorkUnits,
    pub trace_publication_requested: bool,
    #[serde(flatten)]
    pub derived_source: Option<AdHoc<'a>>,
    #[serde(default, skip_serializing_if = "is_empty")]
    pub observables: Cow<'a, [String]>,
}

fn is_empty(items: &[String]) -> bool {
    items.is_empty()
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum TracePublication<'a> {
    Saved {
        name: Cow<'a, str>,
        sha256: Cow<'a, str>,
    },
    Failed {
        diagnostic: DiagnosticReport<'a>,
    },
    Unavailable {},
    NotRequested {},
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ReplayState<'a> {
    Verified {
        sha256: Cow<'a, str>,
        work: WorkUnits,
        lasso: Option<Cow<'a, Lasso>>,
        calls: usize,
    },
    Cutoff {},
    Error {},
    NotApplicable {},
    Unstarted {},
}

impl ReplayState<'_> {
    fn status(&self) -> StageStatus {
        match self {
            Self::Verified { .. } => StageStatus::Verified,
            Self::Cutoff {} => StageStatus::Cutoff,
            Self::Error {} => StageStatus::Error,
            Self::NotApplicable {} => StageStatus::NotApplicable,
            Self::Unstarted {} => StageStatus::Unstarted,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Replay<'a> {
    #[serde(flatten)]
    pub state: ReplayState<'a>,
    pub publication: TracePublication<'a>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Side<'a> {
    pub scenario: Cow<'a, str>,
    pub origin: Origin,
    pub search_status: StageStatus,
    pub result: Option<Value>,
    pub diagnostic: Option<DiagnosticReport<'a>>,
    pub trigger_coverage: Option<TriggerCoverage>,
    pub replay: Replay<'a>,
    pub assumptions: Option<Assumptions<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum DiagramPublication<'a> {
    Saved {},
    Unavailable {},
    Failed { diagnostic: DiagnosticReport<'a> },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Report<'a> {
    pub schema: Schema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub request: Request<'a>,
    pub status: ReportStatus,
    pub diagnostic: Option<DiagnosticReport<'a>>,
    pub work: WorkUnits,
    pub work_is_lower_bound: bool,
    pub stages: Vec<Stage>,
    pub baseline: Option<Side<'a>>,
    pub alternative: Option<Side<'a>>,
    pub input_changes: Option<InputChanges<'a>>,
    pub assessment: Option<Assessment<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagram: Option<DiagramPublication<'a>>,
}

impl Report<'static> {
    /// Decode the single report and check that its side and stage claims agree.
    /// Replaying a trace or checking the models requires the engine.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        let request = &value["request"];
        let ad_hoc = request.get("ad_hoc").is_some();
        if ad_hoc != request.get("baseline_source_sha256").is_some()
            || request.get("ad_hoc").is_some_and(|field| field != true)
            || request
                .get("baseline_source_sha256")
                .is_some_and(|value| !value.is_null() && !value.as_str().is_some_and(digest))
        {
            return Err(de::Error::custom("inconsistent ad hoc contrast source"));
        }
        let report: Self = serde_json::from_value(value)?;
        if ad_hoc != report.request.derived_source.is_some() {
            return Err(de::Error::custom("missing ad hoc contrast source"));
        }
        use StageName::*;
        let complete = report.status == ReportStatus::Complete;
        let requested = report.request.trace_publication_requested;
        let valid = match (
            &report.baseline,
            &report.alternative,
            report.stages.as_slice(),
        ) {
            (None, None, []) => {
                report.status != ReportStatus::Complete
                    && report.diagnostic.is_some()
                    && !report.work_is_lower_bound
                    && report.work.0 == 0
                    && report.input_changes.is_none()
                    && report.assessment.is_none()
            }
            (Some(baseline), Some(alternative), [bc, br, ba, aa, assessment, ac, ar]) => {
                let paired_assumptions = match (ba.status, aa.status) {
                    (StageStatus::NotApplicable, StageStatus::NotApplicable) => {
                        report.request.mode == Mode::Behavior
                            && report
                                .input_changes
                                .as_ref()
                                .is_none_or(|changes| changes.fairness.is_none())
                            && [&baseline.replay.state, &alternative.replay.state]
                                .iter()
                                .all(|state| {
                                    !matches!(state, ReplayState::Verified { lasso: Some(_), .. })
                                })
                    }
                    (StageStatus::NotApplicable, _) | (_, StageStatus::NotApplicable) => false,
                    (StageStatus::Complete, _) => !complete || aa.status == StageStatus::Complete,
                    (_, StageStatus::Unstarted) => !complete,
                    _ => false,
                };
                [
                    bc.name,
                    br.name,
                    ba.name,
                    aa.name,
                    assessment.name,
                    ac.name,
                    ar.name,
                ] == [
                    BaselineCheck,
                    BaselineReplay,
                    BaselineAssumptions,
                    AlternativeAssumptions,
                    Assessment,
                    AlternativeCheck,
                    AlternativeReplay,
                ] && baseline.scenario == report.request.baseline
                    && alternative.scenario == report.request.alternative
                    && baseline.origin == report.request.baseline_origin
                    && baseline.coherent(bc, br, requested, complete)
                    && alternative.coherent(ac, ar, requested, complete)
                    && paired_assumptions
                    && assumptions::coherent(baseline.assumptions.as_ref(), ba)
                    && assumptions::coherent(alternative.assumptions.as_ref(), aa)
                    && changes::coherent(
                        report.input_changes.as_ref(),
                        report.request.mode,
                        baseline.assumptions.as_ref(),
                        alternative.assumptions.as_ref(),
                    )
                    && assessment_contract::coherent(
                        report.assessment.as_ref(),
                        assessment,
                        report.request.mode,
                        baseline,
                        alternative,
                        &report.request.observables,
                    )
                    && (!complete
                        || (report.diagnostic.is_none()
                            && ac.status == StageStatus::Complete
                            && (bc.status == StageStatus::Complete
                                || (baseline.origin == Origin::Supplied
                                    && br.status == StageStatus::Verified))
                            && report.stages.iter().all(|stage| {
                                matches!(
                                    stage.status,
                                    StageStatus::Complete
                                        | StageStatus::Verified
                                        | StageStatus::NotApplicable
                                )
                            })))
            }
            _ => false,
        };
        let known = report
            .stages
            .iter()
            .filter_map(|stage| stage.work)
            .try_fold(0u64, |total, units| total.checked_add(units.0));
        let incomplete_charge = report.stages.iter().any(|stage| {
            stage.work.is_none() && matches!(stage.status, StageStatus::Cutoff | StageStatus::Error)
        });
        if !valid
            || report.work.0 > report.request.work_limit.0
            || known != Some(report.work.0)
            || incomplete_charge != report.work_is_lower_bound
        {
            return Err(de::Error::custom("inconsistent contrast report"));
        }
        Ok(report)
    }
}

impl Side<'_> {
    fn coherent(&self, search: &Stage, replay: &Stage, requested: bool, complete: bool) -> bool {
        let verdict = self
            .result
            .as_ref()
            .and_then(|result| result["verdict"].as_str());
        let expected = match (
            self.origin,
            verdict,
            &self.diagnostic,
            &self.trigger_coverage,
        ) {
            (Origin::Supplied, None, None, None) => StageStatus::NotApplicable,
            (Origin::Search, None, None, None) => StageStatus::Unstarted,
            (Origin::Search, Some("cutoff"), None, Some(_)) => StageStatus::Cutoff,
            (Origin::Search, Some("holds" | "violation"), None, Some(_)) => StageStatus::Complete,
            (Origin::Search, None, Some(error), Some(_)) => {
                if error.kind == crate::check::v2::DiagnosticKind::Cutoff {
                    StageStatus::Cutoff
                } else {
                    StageStatus::Error
                }
            }
            _ => return false,
        };
        let replay_matches_search = match (self.origin, verdict) {
            (Origin::Supplied, _) => replay.status != StageStatus::NotApplicable,
            (Origin::Search, Some("holds")) => replay.status == StageStatus::NotApplicable,
            (Origin::Search, Some("violation")) if complete => {
                replay.status == StageStatus::Verified
            }
            (Origin::Search, Some("violation")) => replay.status != StageStatus::NotApplicable,
            _ => replay.status == StageStatus::Unstarted,
        };
        self.result.is_some() == verdict.is_some()
            && expected == self.search_status
            && expected == search.status
            && requested != matches!(&self.replay.publication, TracePublication::NotRequested {})
            && replay_matches_search
            && self.replay.coherent(replay)
    }
}

impl Replay<'_> {
    fn coherent(&self, stage: &Stage) -> bool {
        if self.state.status() != stage.status {
            return false;
        }
        if let ReplayState::Verified { work, .. } = &self.state
            && stage.work != Some(*work)
        {
            return false;
        }
        match (&self.state, &self.publication) {
            (
                ReplayState::Verified { sha256, .. },
                TracePublication::Saved { sha256: saved, .. },
            ) => sha256 == saved && digest(sha256),
            (
                ReplayState::Verified { sha256, .. },
                TracePublication::Failed { .. } | TracePublication::NotRequested {},
            ) => digest(sha256),
            (ReplayState::Verified { .. }, _)
            | (_, TracePublication::Saved { .. } | TracePublication::Failed { .. }) => false,
            _ => true,
        }
    }
}

pub(super) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Report<'static>>()
}
