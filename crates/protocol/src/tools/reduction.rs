//! Bounded WebMCP inputs for reduction planning and explicit traversal.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{
    ModelSource,
    bounded::{NameList, QueryName, WorkAllowance},
};
use crate::{
    reduced_safety::AtomClass,
    reduction_plan,
    strict_json::Strict,
    wire::reduction::{ReductionArguments, ReductionRequest},
};

const MAX_CLASSES: usize = 16;
const MAX_SWAPS: usize = 16;
type Members = NameList<2, 17>;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct InspectReductionToolArguments(Arguments);

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct CheckReducedSafetyToolArguments(Arguments);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Arguments {
    source: ModelSource,
    scenario: QueryName,
    property: QueryName,
    work_limit: WorkAllowance,
    #[cfg_attr(feature = "report-schema", schemars(with = "WorkAllowance"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    analysis_work_limit: Option<WorkAllowance>,
    #[cfg_attr(feature = "report-schema", schemars(schema_with = "class_schema"))]
    #[serde(
        default,
        deserialize_with = "supplied",
        skip_serializing_if = "Option::is_none"
    )]
    classes: Option<Vec<Class>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Class {
    sort: QueryName,
    members: Members,
}

impl<'de> Deserialize<'de> for InspectReductionToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        arguments(d).map(Self)
    }
}

impl InspectReductionToolArguments {
    pub fn engine_request(&self) -> ReductionRequest<'_> {
        ReductionRequest::InspectReduction(self.0.request())
    }
}

impl<'de> Deserialize<'de> for CheckReducedSafetyToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        arguments(d).map(Self)
    }
}

impl CheckReducedSafetyToolArguments {
    pub fn engine_request(&self) -> ReductionRequest<'_> {
        ReductionRequest::CheckReducedSafety(self.0.request())
    }
}

impl Arguments {
    fn request(&self) -> ReductionArguments<'_> {
        let classes = self
            .classes
            .iter()
            .flatten()
            .map(|class| AtomClass {
                sort: class.sort.as_str().into(),
                members: class.members.iter().map(Into::into).collect(),
            })
            .collect();
        ReductionArguments {
            source: self.source.as_str().into(),
            request: reduction_plan::Request {
                scenario: self.scenario.as_str().into(),
                property: self.property.as_str().into(),
                work_limit: self.work_limit.units(),
                analysis_work_limit: self.analysis_work_limit.as_ref().map(WorkAllowance::units),
                classes,
            },
        }
    }
}

fn arguments<'de, D: Deserializer<'de>>(d: D) -> Result<Arguments, D::Error> {
    let Strict(raw) = Strict::deserialize(d)?;
    if !raw.is_object()
        || raw.get("classes").is_some_and(|classes| {
            classes
                .as_array()
                .is_none_or(|classes| classes.iter().any(|class| !class.is_object()))
        })
    {
        return Err(D::Error::custom(
            "expected reduction tool and class records",
        ));
    }
    let args = Arguments::deserialize(&raw).map_err(D::Error::custom)?;
    if args
        .classes
        .as_deref()
        .is_some_and(|classes| !valid_class_list(classes))
    {
        return Err(D::Error::custom(
            "reduction supports up to 16 distinct classes and 16 total swaps",
        ));
    }
    Ok(args)
}

fn valid_class_list(classes: &[Class]) -> bool {
    classes.len() <= MAX_CLASSES
        && classes
            .iter()
            .map(|class| class.sort.as_str())
            .collect::<BTreeSet<_>>()
            .len()
            == classes.len()
        && classes
            .iter()
            .map(|class| class.members.iter().count() - 1)
            .sum::<usize>()
            <= MAX_SWAPS
}

#[cfg(feature = "report-schema")]
fn class_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    use schemars::JsonSchema;
    schemars::json_schema!({
        "type": "array",
        "minItems": 0,
        "maxItems": MAX_CLASSES,
        "items": Class::json_schema(generator),
    })
}

fn supplied<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[cfg(feature = "report-schema")]
pub(crate) fn inspect_schema() -> schemars::Schema {
    tool_schema::<InspectReductionToolArguments>()
}

#[cfg(feature = "report-schema")]
pub(crate) fn check_schema() -> schemars::Schema {
    tool_schema::<CheckReducedSafetyToolArguments>()
}

#[cfg(feature = "report-schema")]
fn tool_schema<T: schemars::JsonSchema>() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<T>();
    schema.insert("x-workbench-max-reduction-swaps".into(), MAX_SWAPS.into());
    schema
}
