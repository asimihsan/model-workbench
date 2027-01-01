//! Model declaration requests and source-ordered declaration reports.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{
    Scope,
    check::v2::{BatchFilters, QueryDescription, SelectedQueries},
    editor::Locations,
    strict_json::Strict,
};

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum DescribeRequest<'a> {
    Describe(DescribeArguments<'a>),
}

impl<'de> Deserialize<'de> for DescribeRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Strict(mut request) = Strict::deserialize(deserializer)?;
        let fields = request
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a describe request object"))?;
        if fields
            .remove("operation")
            .as_ref()
            .and_then(serde_json::Value::as_str)
            != Some("describe")
        {
            return Err(D::Error::custom("expected the describe operation"));
        }
        DescribeArguments::deserialize(&request)
            .map(Self::Describe)
            .map_err(D::Error::custom)
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DescribeArguments<'a> {
    pub source: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_variables: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_fairness_groups: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_reduction_choices: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_locations: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_action_locations: bool,
    #[serde(
        default,
        deserialize_with = "BatchFilters::deserialize_record",
        skip_serializing_if = "BatchFilters::is_empty"
    )]
    pub filters: BatchFilters,
}

macro_rules! presentation_policy {
    ($($flag:ident),+ $(,)?) => {
        #[cfg(feature = "report-schema")]
        const PRESENTATION_FLAGS: &[&str] = &[$(stringify!($flag)),+];

        impl DescribeArguments<'_> {
            pub fn requires_presentation(&self) -> bool {
                $(self.$flag)||+
            }
        }
    };
}

presentation_policy!(include_fairness_groups, include_reduction_choices);

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<DescribeRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-flags".into(),
        serde_json::json!(PRESENTATION_FLAGS),
    );
    schema
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DescribeKind {
    Description,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DescribeReport<'a> {
    pub kind: DescribeKind,
    pub description: ModelDescription<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fairness_groups: Option<Vec<Option<usize>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduction_choices: Option<Scope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variables: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<SelectedQueries>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locations: Option<Locations>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ModelDescription<'a> {
    pub model: Cow<'a, str>,
    pub queries: Vec<QueryDescription<'a>>,
}
