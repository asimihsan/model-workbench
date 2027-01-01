//! Public inputs for tools that orchestrate multiple checked engine requests.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{NameList, QueryName, WorkAllowance},
};
use crate::{
    WorkUnits,
    check::v2::{BatchFilters, SolverMode},
    strict_json::Strict,
    wire::{
        check::{CheckOptions, CheckRequest, VerifiedCheckArguments, string_enum},
        describe::{DescribeArguments, DescribeRequest},
    },
};

type FilterNames = NameList<1, 32>;
type ScenarioNames = NameList<2, 32>;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct CheckAllToolArguments(CheckAllInput);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CheckAllInput {
    source: ModelSource,
    #[cfg_attr(feature = "report-schema", schemars(schema_with = "solver_schema"))]
    #[serde(deserialize_with = "string_enum")]
    solver: SolverMode,
    work_limit: WorkAllowance,
    #[cfg_attr(feature = "report-schema", schemars(with = "FilterNames"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    scenarios: Option<FilterNames>,
    #[cfg_attr(feature = "report-schema", schemars(with = "FilterNames"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    properties: Option<FilterNames>,
    /// Share compatible safety checks by default. Set false for independent checks. Inspect shared_groups for actual use.
    #[cfg_attr(feature = "report-schema", schemars(with = "bool"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    share_safety: Option<bool>,
}

impl<'de> Deserialize<'de> for CheckAllToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl CheckAllToolArguments {
    pub fn describe_request(&self) -> DescribeRequest<'_> {
        let names = |list: &Option<FilterNames>| {
            list.iter()
                .flat_map(NameList::iter)
                .map(str::to_owned)
                .collect()
        };
        DescribeRequest::Describe(DescribeArguments {
            source: self.0.source.as_str().into(),
            include_variables: true,
            filters: BatchFilters {
                scenarios: names(&self.0.scenarios),
                properties: names(&self.0.properties),
            },
            ..Default::default()
        })
    }

    pub fn share_safety(&self) -> bool {
        self.0.share_safety.unwrap_or(true)
    }

    pub fn row_request<'a>(&'a self, scenario: &'a str, property: &'a str) -> CheckRequest<'a> {
        verified(
            self.0.source.as_str(),
            scenario,
            property,
            self.0.solver,
            self.0.work_limit.units(),
        )
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct CompareScenariosToolArguments(CompareInput);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CompareInput {
    source: ModelSource,
    property: QueryName,
    scenarios: ScenarioNames,
    #[cfg_attr(feature = "report-schema", schemars(schema_with = "solver_schema"))]
    #[serde(deserialize_with = "string_enum")]
    solver: SolverMode,
    work_limit: WorkAllowance,
}

impl<'de> Deserialize<'de> for CompareScenariosToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        record(d).map(Self)
    }
}

impl CompareScenariosToolArguments {
    /// The first query is the baseline. Preserve the supplied scenario order.
    pub fn row_requests(&self) -> impl Iterator<Item = CheckRequest<'_>> {
        self.0.scenarios.iter().map(|scenario| {
            verified(
                self.0.source.as_str(),
                scenario,
                self.0.property.as_str(),
                self.0.solver,
                self.0.work_limit.units(),
            )
        })
    }
}

fn verified<'a>(
    source: &'a str,
    scenario: &'a str,
    property: &'a str,
    solver: SolverMode,
    limit: WorkUnits,
) -> CheckRequest<'a> {
    CheckRequest::CheckVerified(VerifiedCheckArguments {
        source: source.into(),
        scenario: scenario.into(),
        property: property.into(),
        solver,
        instance: None,
        options: CheckOptions {
            work_limit: Some(limit),
            ..Default::default()
        },
    })
}

fn record<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    let Strict(raw) = Strict::deserialize(d)?;
    if !raw.is_object() {
        return Err(D::Error::custom("expected a batch tool argument record"));
    }
    T::deserialize(&raw).map_err(D::Error::custom)
}

fn supplied<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[cfg(feature = "report-schema")]
fn solver_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    <SolverMode as schemars::JsonSchema>::json_schema(generator)
}
