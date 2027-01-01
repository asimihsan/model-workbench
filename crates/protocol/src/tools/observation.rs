//! Bounded public query inputs shared by static and live observations.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{QueryName, WorkAllowance},
};
use crate::{
    strict_json::Strict,
    wire::observation::{ObservationArguments, ObservationRequest},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservationTool {
    InspectProperty,
    InvariantCoverage,
    PendingCoverage,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ObservationToolArguments(Arguments);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Arguments {
    source: ModelSource,
    scenario: QueryName,
    property: QueryName,
    work_limit: WorkAllowance,
}

impl<'de> Deserialize<'de> for ObservationToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(input) = Strict::deserialize(d)?;
        if !input.is_object() {
            return Err(D::Error::custom(
                "expected an observation tool argument record",
            ));
        }
        Arguments::deserialize(&input)
            .map(Self)
            .map_err(D::Error::custom)
    }
}

impl ObservationToolArguments {
    pub fn engine_request(&self, tool: ObservationTool) -> ObservationRequest<'_> {
        let input = &self.0;
        let arguments = ObservationArguments {
            source: input.source.as_str().into(),
            scenario: input.scenario.as_str().into(),
            property: input.property.as_str().into(),
            work_limit: input.work_limit.units(),
        };
        match tool {
            ObservationTool::InspectProperty => ObservationRequest::InspectProperty(arguments),
            ObservationTool::InvariantCoverage => ObservationRequest::InvariantCoverage(arguments),
            ObservationTool::PendingCoverage => ObservationRequest::PendingCoverage(arguments),
        }
    }
}
