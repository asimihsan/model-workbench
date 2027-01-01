//! Query selection and execution options at the engine boundary.

use std::borrow::Cow;

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error as _, IntoDeserializer},
};

use crate::{
    WorkUnits,
    check::v2::{CanonicalRows, ExecutionMode, GenerationMode, SolverMode},
    strict_json::Strict,
};

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum CheckRequest<'a> {
    Check(OrdinaryCheckArguments<'a>),
    CheckPinned(PinnedCheckArguments<'a>),
    CheckVerified(VerifiedCheckArguments<'a>),
}

impl<'de> Deserialize<'de> for CheckRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Strict(mut request) = Strict::deserialize(deserializer)?;
        let fields = request
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a check request object"))?;
        let operation = fields.remove("operation");
        let decoded = match operation.as_ref().and_then(serde_json::Value::as_str) {
            Some("check") => OrdinaryCheckArguments::deserialize(&request).map(Self::Check),
            Some("check_pinned") => {
                PinnedCheckArguments::deserialize(&request).map(Self::CheckPinned)
            }
            Some("check_verified") => {
                VerifiedCheckArguments::deserialize(&request).map(Self::CheckVerified)
            }
            _ => return Err(D::Error::custom("expected a check operation")),
        };
        decoded.map_err(D::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OrdinaryCheckArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    #[serde(default, deserialize_with = "check_options")]
    pub options: CheckOptions,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_trace: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_instance: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PinnedCheckArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub instance: Cow<'a, str>,
    #[serde(default, deserialize_with = "check_options")]
    pub options: CheckOptions,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct VerifiedCheckArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    #[serde(deserialize_with = "string_enum")]
    pub solver: SolverMode,
    #[serde(
        default,
        deserialize_with = "supplied_instance",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "report-schema", schemars(with = "Cow<'a, str>"))]
    pub instance: Option<Cow<'a, str>>,
    #[serde(default, deserialize_with = "check_options")]
    pub options: CheckOptions,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CheckOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_limit: Option<WorkUnits>,
    #[serde(default, deserialize_with = "string_enum")]
    pub generation: GenerationMode,
    #[serde(default, deserialize_with = "string_enum")]
    pub execution: ExecutionMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symmetry: Option<CanonicalRows>,
}

fn check_options<'de, D: Deserializer<'de>>(d: D) -> Result<CheckOptions, D::Error> {
    let Strict(options) = Strict::deserialize(d)?;
    if !options.is_object()
        || options
            .get("symmetry")
            .is_some_and(|symmetry| !symmetry.is_object() && !symmetry.is_null())
    {
        return Err(D::Error::custom("check options must be JSON records"));
    }
    CheckOptions::deserialize(&options).map_err(D::Error::custom)
}

fn string_enum<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(d)?.into_deserializer())
}

fn supplied_instance<'de, 'a, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Cow<'a, str>>, D::Error> {
    String::deserialize(d).map(|text| Some(Cow::Owned(text)))
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VerifiedCheckKind {
    VerifiedCheck,
}

/// A solver report with the exact portable artifacts needed for replay.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct VerifiedCheckReport<'a> {
    pub kind: VerifiedCheckKind,
    pub result: crate::check::v2::CheckResultV2<'a>,
    pub instance_artifact: Option<String>,
    pub trace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "report-schema", schemars(with = "String"))]
    pub pin_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "report-schema", schemars(with = "Vec<String>"))]
    pub canonical_keys: Option<&'a [String]>,
}
