//! Public tool inputs for replay, replay diagrams and loop shortening.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{Text, WorkAllowance},
};
use crate::{
    diagram::DiagramDetail,
    strict_json::Strict,
    wire::{
        check::string_enum,
        replay::{ReplayArguments, ReplayDiagramArguments, ReplayRequest, ShortenLoopArguments},
    },
};

type TraceText = Text<1_048_576>;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ReplayToolArguments(ReplayInput);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ReplayInput {
    source: ModelSource,
    /// Exact Workbench trace JSON text, up to 1 MiB. Do not reserialize.
    trace: TraceText,
    work_limit: WorkAllowance,
    /// Include loop fairness and the steps that disable each shown action. Finite replays return null fairness.
    #[cfg_attr(feature = "report-schema", schemars(with = "bool"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    explain_fairness: Option<bool>,
    /// Additional work allowance for guard diagnosis. Requires explain_fairness.
    #[cfg_attr(feature = "report-schema", schemars(with = "WorkAllowance"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    guard_work_limit: Option<WorkAllowance>,
}

impl<'de> Deserialize<'de> for ReplayToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let input: ReplayInput = record(d)?;
        if input.guard_work_limit.is_some() && input.explain_fairness != Some(true) {
            return Err(D::Error::custom(
                "guard_work_limit requires explain_fairness",
            ));
        }
        Ok(Self(input))
    }
}

impl ReplayToolArguments {
    pub fn engine_request(&self) -> ReplayRequest<'_> {
        ReplayRequest::Replay(ReplayArguments {
            source: self.0.source.as_str().into(),
            trace: self.0.trace.as_str().into(),
            work_limit: Some(self.0.work_limit.units()),
            explain_fairness: self.0.explain_fairness.unwrap_or_default(),
            guard_work_limit: self.0.guard_work_limit.as_ref().map(WorkAllowance::units),
        })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ReplayDiagramToolArguments(DiagramInput);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct DiagramInput {
    source: ModelSource,
    /// Exact Workbench trace JSON text, up to 1 MiB. Do not reserialize.
    trace: TraceText,
    work_limit: WorkAllowance,
    /// Defaults to explained. Use full to include scenario bindings and the initial state.
    #[cfg_attr(
        feature = "report-schema",
        schemars(schema_with = "diagram_detail_schema")
    )]
    #[serde(
        default,
        deserialize_with = "supplied_detail",
        skip_serializing_if = "Option::is_none"
    )]
    detail: Option<DiagramDetail>,
}

impl<'de> Deserialize<'de> for ReplayDiagramToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl ReplayDiagramToolArguments {
    pub fn engine_request(&self) -> ReplayRequest<'_> {
        ReplayRequest::ReplayDiagram(ReplayDiagramArguments {
            source: self.0.source.as_str().into(),
            trace: self.0.trace.as_str().into(),
            work_limit: Some(self.0.work_limit.units()),
            detail: self.0.detail.unwrap_or_default(),
        })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ShortenLoopToolArguments(ShortenInput);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ShortenInput {
    source: ModelSource,
    /// Exact Workbench trace JSON text, up to 1 MiB. Do not reserialize.
    trace: TraceText,
    work_limit: WorkAllowance,
}

impl<'de> Deserialize<'de> for ShortenLoopToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl ShortenLoopToolArguments {
    pub fn engine_request(&self) -> ReplayRequest<'_> {
        ReplayRequest::ShortenLoop(ShortenLoopArguments {
            source: self.0.source.as_str().into(),
            trace: self.0.trace.as_str().into(),
            work_limit: self.0.work_limit.units(),
        })
    }
}

fn record<'de, D: Deserializer<'de>, Input: serde::de::DeserializeOwned>(
    d: D,
) -> Result<Input, D::Error> {
    let Strict(raw) = Strict::deserialize(d)?;
    if !raw.is_object() {
        return Err(D::Error::custom("expected a replay tool argument record"));
    }
    Input::deserialize(&raw).map_err(D::Error::custom)
}

fn supplied<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn supplied_detail<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DiagramDetail>, D::Error> {
    string_enum(d).map(Some)
}

#[cfg(feature = "report-schema")]
fn diagram_detail_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    <DiagramDetail as schemars::JsonSchema>::json_schema(generator)
}
